use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::{
    files::{self, FileError},
    monitor::MonitorRegistry,
    slot::Slot,
};

/// What Mindo remembers between sessions. It changes with every wallpaper, so
/// it lives apart from the configuration.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub paused: bool,
    /// Shuffles the random order.
    pub(crate) seed: u64,
    /// The last image handed out, in either order.
    pub(crate) cursor: Option<PathBuf>,
    /// The same two, for each source other than the general folders.
    pub(crate) positions: BTreeMap<String, Position>,
    /// Shown before, in any slot and without repeating: the latest first.
    pub(crate) recent: Vec<PathBuf>,
    pub(crate) monitors: MonitorRegistry,
    /// Includes slots that do not exist now, in every mode.
    #[serde(serialize_with = "serialize_list", deserialize_with = "deserialize_list")]
    pub(crate) assignments: BTreeMap<Slot, Assignment>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Position {
    pub seed: u64,
    pub cursor: Option<PathBuf>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Assignment {
    pub image: PathBuf,
    /// Chosen by the user, so it may repeat or be outside the folders.
    #[serde(default)]
    pub manual: bool,
}

impl State {
    /// A missing file means a fresh state. A damaged one is an error.
    pub fn load(path: &Path) -> Result<Self, FileError> {
        match files::read(path)? {
            None => Ok(Self::default()),
            Some(text) => serde_json::from_str(&text)
                .map_err(|e| FileError::Invalid { path: path.into(), message: e.to_string() }),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), FileError> {
        let text = serde_json::to_string_pretty(self)
            .map_err(|e| FileError::Invalid { path: path.into(), message: e.to_string() })?;
        files::write_atomic(path, text.as_bytes())
    }
}

// JSON keys must be strings, so the assignments are stored as a list.

#[derive(Serialize, Deserialize)]
struct Entry<S, A> {
    #[serde(flatten)]
    slot: S,
    #[serde(flatten)]
    assignment: A,
}

fn serialize_list<S: Serializer>(
    map: &BTreeMap<Slot, Assignment>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(map.iter().map(|(slot, assignment)| Entry { slot, assignment }))
}

fn deserialize_list<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<Slot, Assignment>, D::Error> {
    let entries = Vec::<Entry<Slot, Assignment>>::deserialize(deserializer)?;
    Ok(entries.into_iter().map(|entry| (entry.slot, entry.assignment)).collect())
}
