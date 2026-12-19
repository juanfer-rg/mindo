use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{
    files::{self, FileError},
    interval::Interval,
    library::expand_home,
    slot::Mode,
    source::{Place, Source, is_complete},
};

/// How many folders are read at most: the general ones and the ones of the
/// places. A folder inside another one is part of it.
pub const MAX_FOLDERS: usize = 5;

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
        let config: Self = match without_favorites(&text) {
            Some(table) => table.try_into(),
            None => toml::from_str(&text),
        }
        .map_err(|e: toml::de::Error| invalid(e.to_string()))?;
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

    /// The first `MAX_FOLDERS` folders, the general ones first. A file written
    /// by hand may have more: they are left out, but stay in the file.
    pub fn folders_to_read(&self) -> Vec<PathBuf> {
        let mut folders = self.separate_folders();
        folders.truncate(MAX_FOLDERS);
        folders
    }

    /// The folders over the limit.
    pub fn folders_left_out(&self) -> Vec<PathBuf> {
        self.separate_folders().into_iter().skip(MAX_FOLDERS).collect()
    }

    /// Whether the change from the old configuration respects the limit. What
    /// was already over it can still be edited, but not grow.
    pub fn check_new_folders(&self, old: &Self) -> Result<(), String> {
        let known = old.separate_folders();
        let folders = self.separate_folders();
        if folders.len() <= MAX_FOLDERS || folders.iter().all(|folder| is_inside(folder, &known)) {
            return Ok(());
        }
        Err(format!("Mindo reads {MAX_FOLDERS} folders at most, counting the ones of the places"))
    }

    /// Every folder once, without the ones inside others.
    fn separate_folders(&self) -> Vec<PathBuf> {
        let of_places = self.places.iter().filter_map(|place| match &place.source {
            Source::Folder(folder) => Some(folder),
            Source::Image(_) => None,
        });
        let mut all: Vec<PathBuf> = Vec::new();
        for folder in self.folders.iter().chain(of_places).map(|folder| expand_home(folder)) {
            if !all.contains(&folder) {
                all.push(folder);
            }
        }
        let is_separate = |folder: &&PathBuf| {
            !all.iter().any(|other| other != *folder && folder.starts_with(other))
        };
        all.iter().filter(is_separate).cloned().collect()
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

/// Whether it is one of those folders, or is below one of them.
pub fn is_inside(folder: &Path, folders: &[PathBuf]) -> bool {
    let folder = expand_home(folder);
    folders.iter().any(|known| folder.starts_with(known))
}

/// Development versions had favorites. Their places use the general folders
/// now. `None` if the text has none, or cannot be read.
fn without_favorites(text: &str) -> Option<toml::Table> {
    let mut table: toml::Table = toml::from_str(text).ok()?;
    let mut found = table.remove("favorites").is_some();
    if let Some(places) = table.get_mut("places").and_then(toml::Value::as_array_mut) {
        places.retain(|place| {
            let is_favorites = place.get("favorites").is_some();
            found |= is_favorites;
            !is_favorites
        });
    }
    found.then_some(table)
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
            places: vec![
                Place {
                    slot: Slot::Workspace { workspace: 2 },
                    source: Source::Folder("~/Pictures/a".into()),
                },
                Place {
                    slot: Slot::Combined { workspace: 1, monitor: monitor.clone() },
                    source: Source::Image("/pictures/one.jpg".into()),
                },
                Place { slot: Slot::Monitor { monitor }, source: Source::Folder("/b".into()) },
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
            ("[[places]]\nfolder = \"/a\"", "needs a workspace"),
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
    fn files_with_favorites_keep_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let text = "mode = \"monitor\"\nfolders = [\"/a\"]\nfavorites = [\"/a/1.jpg\"]\n\
                    [[places]]\nworkspace = 1\nfavorites = true\n\
                    [[places]]\nworkspace = 2\nfolder = \"/b\"\n";
        fs::write(&path, text).unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!((config.mode, &config.folders), (Mode::Monitor, &vec!["/a".into()]));
        let slot = Slot::Workspace { workspace: 2 };
        assert_eq!(config.places, [Place { slot, source: Source::Folder("/b".into()) }]);
        // Reading does not write.
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
        config.save(&path).unwrap();
        assert!(!fs::read_to_string(&path).unwrap().contains("favorites"));
        assert_eq!(Config::load(&path).unwrap(), config);
    }

    fn with_folders(general: &[&str], own: &[&str]) -> Config {
        let place = |(i, folder): (usize, &&str)| Place {
            slot: Slot::Workspace { workspace: i as u32 + 1 },
            source: Source::Folder(folder.into()),
        };
        Config {
            folders: general.iter().map(PathBuf::from).collect(),
            places: own.iter().enumerate().map(place).collect(),
            ..Config::default()
        }
    }

    #[test]
    fn the_limit_counts_every_separate_folder_once() {
        let four = with_folders(&["/a", "/b", "/a/inside"], &["/c", "/b/inside", "/c", "/d"]);
        let folders: Vec<PathBuf> = ["/a", "/b", "/c", "/d"].map(Into::into).into();
        assert_eq!(four.folders_to_read(), folders);

        let five = with_folders(&["/a", "/b", "/a/inside", "/ab"], &["/c", "/d"]);
        assert!(five.check_new_folders(&four).is_ok());
        assert!(five.folders_left_out().is_empty());
        for six in [
            with_folders(&["/a", "/b", "/ab", "/new"], &["/c", "/d"]),
            with_folders(&["/a", "/b", "/ab"], &["/c", "/d", "/new"]),
        ] {
            assert!(six.check_new_folders(&five).unwrap_err().contains("5 folders at most"));
        }
        // One that holds two of them leaves room.
        let parent = with_folders(&["/a", "/b", "/ab", "/p"], &["/p/c", "/p/d"]);
        assert!(parent.check_new_folders(&five).is_ok());
    }

    #[test]
    fn a_file_over_the_limit_is_read_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("config.toml");
        let seven = with_folders(&["/1", "/2", "/3", "/4"], &["/5", "/6", "/7"]);
        seven.save(&path).unwrap();
        let loaded = Config::load(&path).unwrap();
        assert_eq!(loaded, seven);
        assert_eq!(loaded.folders_to_read().len(), MAX_FOLDERS);
        assert_eq!(loaded.folders_left_out(), [PathBuf::from("/6"), "/7".into()]);

        // It can change and shrink, but not take others.
        let fewer = with_folders(&["/2", "/3", "/4"], &["/5", "/6", "/7"]);
        assert!(fewer.check_new_folders(&seven).is_ok());
        let others = with_folders(&["/2", "/3", "/4", "/8"], &["/5", "/6", "/7"]);
        assert!(others.check_new_folders(&seven).is_err());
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
