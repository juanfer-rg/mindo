use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{monitor::MonitorId, slot::Slot};

/// Where a slot takes its wallpapers from, when the user wants something else
/// than the general folders.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    /// Always the same one.
    Image(PathBuf),
    Folder(PathBuf),
    Favorites,
}

/// The source of one slot, as it is written in the configuration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Entry", into = "Entry")]
pub struct Place {
    pub slot: Slot,
    pub source: Source,
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Entry {
    #[serde(skip_serializing_if = "Option::is_none")]
    workspace: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    monitor: Option<MonitorId>,
    #[serde(skip_serializing_if = "Option::is_none")]
    image: Option<PathBuf>,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder: Option<PathBuf>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    favorites: bool,
}

impl TryFrom<Entry> for Place {
    type Error = String;

    fn try_from(entry: Entry) -> Result<Self, Self::Error> {
        let slot = match (entry.workspace, entry.monitor) {
            (Some(workspace), Some(monitor)) => Slot::Combined { workspace, monitor },
            (Some(workspace), None) => Slot::Workspace { workspace },
            (None, Some(monitor)) => Slot::Monitor { monitor },
            (None, None) => return Err("a place needs a workspace, a monitor or both".into()),
        };
        let source = match (entry.image, entry.folder, entry.favorites) {
            (Some(image), None, false) => Source::Image(checked(image)?),
            (None, Some(folder), false) => Source::Folder(checked(folder)?),
            (None, None, true) => Source::Favorites,
            _ => return Err("a place needs an image, a folder or favorites = true".into()),
        };
        Ok(Self { slot, source })
    }
}

impl From<Place> for Entry {
    fn from(Place { slot, source }: Place) -> Self {
        let mut entry = Self {
            workspace: slot.workspace(),
            monitor: slot.monitor().cloned(),
            ..Self::default()
        };
        match source {
            Source::Image(image) => entry.image = Some(image),
            Source::Folder(folder) => entry.folder = Some(folder),
            Source::Favorites => entry.favorites = true,
        }
        entry
    }
}

fn checked(path: PathBuf) -> Result<PathBuf, String> {
    if is_complete(&path) {
        Ok(path)
    } else {
        Err(format!("\"{}\" must be an absolute path", path.display()))
    }
}

/// Absolute, or relative to the home folder.
pub(crate) fn is_complete(path: &Path) -> bool {
    path.is_absolute() || path.starts_with("~")
}
