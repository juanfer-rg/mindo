use std::{
    collections::{BTreeMap, HashMap, HashSet},
    hash::{BuildHasher, DefaultHasher, Hash, Hasher, RandomState},
    mem,
    path::{Path, PathBuf},
};

use crate::{
    cache::Target,
    config::Order,
    library::{Library, is_in},
    monitor::{MonitorId, MonitorInfo},
    slot::{Mode, Slot},
    source::Source,
    state::{Assignment, Position, State},
};

const HISTORY_LENGTH: usize = 50;
const RECENT_LENGTH: usize = 60;

/// Decides which image goes in each slot.
///
/// Nothing here watches the desktop or the disk: the caller reports changes and
/// then reads the result with `wallpapers`.
#[derive(Clone, Debug)]
pub struct Engine {
    mode: Mode,
    order: Order,
    state: State,
    workspaces: u32,
    monitors: Vec<(MonitorId, MonitorInfo)>,
    /// The slots that exist now in the current mode.
    live: Vec<Slot>,
    history: HashMap<Slot, History>,
    /// Slots that do not use the general folders, in every mode.
    sources: BTreeMap<Slot, Source>,
    /// The images already in the list of recent ones.
    noted: HashSet<PathBuf>,
}

/// The image of one monitor while one workspace is active.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placement {
    pub workspace: u32,
    pub connector: String,
    pub image: PathBuf,
    /// The size in which that monitor needs it.
    pub target: Target,
}

/// Images shown before and, after going back, the ones to return to.
#[derive(Clone, Debug, Default)]
struct History {
    back: Vec<Assignment>,
    forward: Vec<Assignment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Forward,
    Backward,
}

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum SetError {
    #[error("there is no such workspace or monitor in the current mode")]
    UnknownSlot,
    #[error("{0} is not an absolute path to a file")]
    NotAFile(PathBuf),
}

impl Engine {
    /// There are no slots until the first call to `set_layout`.
    pub fn new(mode: Mode, order: Order, mut state: State) -> Self {
        if state.seed == 0 {
            state.seed = RandomState::new().build_hasher().finish();
        }
        Self {
            mode,
            order,
            state,
            workspaces: 0,
            monitors: Vec::new(),
            live: Vec::new(),
            history: HashMap::new(),
            sources: BTreeMap::new(),
            noted: HashSet::new(),
        }
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn state(&self) -> &State {
        &self.state
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.state.paused = paused;
    }

    pub fn set_order(&mut self, order: Order) {
        self.order = order;
    }

    pub fn sources(&self) -> &BTreeMap<Slot, Source> {
        &self.sources
    }

    /// The images shown before, the latest first.
    pub fn recent(&self) -> &[PathBuf] {
        &self.state.recent
    }

    /// Slots whose source changes start using it now. The library must have
    /// been read with these sources.
    pub fn set_sources(&mut self, sources: BTreeMap<Slot, Source>, library: &Library) {
        let old = mem::replace(&mut self.sources, sources);
        for (slot, source) in &self.sources {
            if old.get(slot) == Some(source) {
                continue;
            }
            // What was shown before does not belong to the new source.
            self.history.remove(slot);
            let pool = library.pool(Some(source));
            if let Some(current) = self.state.assignments.get_mut(slot) {
                if is_in(pool, &current.image) {
                    current.manual = false;
                } else if !pool.is_empty() {
                    self.state.assignments.remove(slot);
                }
            }
        }
        let used: HashSet<_> = self.sources.values().filter_map(position_key).collect();
        self.state.positions.retain(|key, _| used.contains(key));
        self.refresh(library);
    }

    /// Switches to the assignments of another mode, as they were left.
    pub fn set_mode(&mut self, mode: Mode, library: &Library) {
        if mode != self.mode {
            self.mode = mode;
            self.live.clear();
            self.refresh(library);
        }
    }

    /// Reports the monitors and the number of workspaces. Slots that still
    /// exist keep their image; new ones never repeat an image on display,
    /// unless the user chose it or there are not enough.
    pub fn set_layout(&mut self, workspaces: u32, monitors: &[MonitorInfo], library: &Library) {
        let (ids, renamed) = self.state.monitors.identify(monitors);
        for (from, to) in &renamed {
            self.rename_monitor(from, to);
        }
        self.workspaces = workspaces;
        self.monitors = ids.into_iter().zip(monitors.iter().cloned()).collect();
        self.refresh(library);
    }

    /// Fills the slots that have no usable image. Call it when the library
    /// changes. With an empty library, such as an unmounted disk, every slot
    /// remembers its image.
    pub fn refresh(&mut self, library: &Library) {
        let ids: Vec<_> = self.monitors.iter().map(|(id, _)| id.clone()).collect();
        let slots = Slot::all(self.mode, self.workspaces, &ids);
        let previous = mem::replace(&mut self.live, slots.clone());

        let mut visible = HashSet::new();
        let mut manual = HashSet::new();
        let mut undecided = Vec::new();
        for slot in slots {
            match self.state.assignments.get(&slot) {
                Some(current)
                    if self.is_usable(&slot, current, library)
                        && (current.manual || previous.contains(&slot)) =>
                {
                    visible.insert(current.image.clone());
                    if current.manual {
                        manual.insert(current.image.clone());
                    }
                }
                _ => undecided.push(slot),
            }
        }
        // Slots that come back choose before the ones seen for the first time.
        // One of them may keep an image the user also chose for another slot:
        // that repetition was already on display, as after a restart.
        undecided.retain(|slot| {
            let current = self.state.assignments.get(slot);
            let current = current.filter(|a| self.is_usable(slot, a, library));
            !current.is_some_and(|current| {
                visible.insert(current.image.clone()) || manual.remove(&current.image)
            })
        });
        for slot in undecided {
            let unseen = |image: &Path| !visible.contains(image);
            if let Some(image) =
                self.pick(&slot, library, Direction::Forward, &[&unseen, &|_| true])
            {
                visible.insert(image.clone());
                self.assign(slot, image);
            }
        }

        let (mode, live) = (self.mode, &self.live);
        self.history.retain(|slot, _| slot.mode() != mode || live.contains(slot));
        self.note_recent();
    }

    /// Changes every slot. Returns whether there was anything to show.
    pub fn next(&mut self, library: &Library) -> bool {
        if library.is_empty() || self.live.is_empty() {
            return false;
        }
        if self
            .live
            .iter()
            .any(|slot| self.history.get(slot).is_some_and(|h| !h.forward.is_empty()))
        {
            self.restore(Direction::Forward, library);
        } else {
            self.advance(Direction::Forward, library);
        }
        self.note_recent();
        true
    }

    /// Goes back to what was shown before. Without history, as after a
    /// restart, it walks the current order backwards.
    pub fn previous(&mut self, library: &Library) -> bool {
        if library.is_empty() || self.live.is_empty() {
            return false;
        }
        if self.live.iter().any(|slot| self.history.get(slot).is_some_and(|h| !h.back.is_empty())) {
            self.restore(Direction::Backward, library);
        } else {
            self.advance(Direction::Backward, library);
        }
        self.note_recent();
        true
    }

    /// Puts an image chosen by the user in one slot, until the next change.
    pub fn set(&mut self, slot: &Slot, image: &Path) -> Result<(), SetError> {
        if !self.live.contains(slot) {
            return Err(SetError::UnknownSlot);
        }
        if !image.is_absolute() || image.to_str().is_none() || !image.is_file() {
            return Err(SetError::NotAFile(image.into()));
        }
        self.remember(slot);
        let assignment = Assignment { image: image.into(), manual: true };
        self.state.assignments.insert(slot.clone(), assignment);
        self.note_recent();
        Ok(())
    }

    /// The image of every slot that exists now.
    pub fn wallpapers(&self) -> Vec<(&Slot, &Path)> {
        self.live
            .iter()
            .filter_map(|slot| Some((slot, self.state.assignments.get(slot)?.image.as_path())))
            .collect()
    }

    /// The slots that exist now in the current mode.
    pub fn slots(&self) -> &[Slot] {
        &self.live
    }

    /// The same as `wallpapers`, for every combination of workspace and
    /// monitor: whoever draws does not need to know the mode.
    pub fn placements(&self) -> Vec<Placement> {
        let mut placements = Vec::new();
        for workspace in 1..=self.workspaces {
            for (id, info) in &self.monitors {
                let slot = Slot::new(self.mode, workspace, id);
                let Some(assignment) = self.state.assignments.get(&slot) else { continue };
                placements.push(Placement {
                    workspace,
                    connector: info.connector.clone(),
                    image: assignment.image.clone(),
                    target: Target::Wallpaper { width: info.width, height: info.height },
                });
            }
        }
        placements
    }

    /// Drops an image that cannot be shown, also where the user chose it. Call
    /// `refresh` afterwards.
    pub fn forget(&mut self, image: &Path) {
        self.state.assignments.retain(|_, assignment| assignment.image != image);
        self.state.recent.retain(|old| old != image);
        self.noted.remove(image);
        for history in self.history.values_mut() {
            history.back.retain(|old| old.image != image);
            history.forward.retain(|old| old.image != image);
        }
    }

    /// What `wallpapers` will return after `next`, to prepare it in advance.
    pub fn upcoming(&self, library: &Library) -> Vec<(Slot, PathBuf)> {
        let mut future = self.clone();
        future.next(library);
        future.wallpapers().into_iter().map(|(slot, image)| (slot.clone(), image.into())).collect()
    }

    /// The sizes in which a slot is shown: one per different monitor size.
    pub fn targets(&self, slot: &Slot) -> Vec<Target> {
        let mut targets = Vec::new();
        for (id, info) in &self.monitors {
            let target = Target::Wallpaper { width: info.width, height: info.height };
            if slot.monitor().is_none_or(|wanted| wanted == id) && !targets.contains(&target) {
                targets.push(target);
            }
        }
        targets
    }

    /// The identity of a connected monitor, given its connector.
    pub fn monitor_at(&self, connector: &str) -> Option<&MonitorId> {
        self.monitors.iter().find(|(_, info)| info.connector == connector).map(|(id, _)| id)
    }

    /// The connector of a connected monitor, given its identity.
    pub fn connector_of(&self, monitor: &MonitorId) -> Option<&str> {
        self.monitors.iter().find(|(id, _)| id == monitor).map(|(_, info)| info.connector.as_str())
    }

    fn advance(&mut self, direction: Direction, library: &Library) {
        let visible = self.visible();
        let mut chosen = HashSet::new();
        let mut slots = self.live.clone();
        if direction == Direction::Backward {
            slots.reverse();
        }
        // They have fewer images to choose from.
        slots.sort_by_key(|slot| !self.sources.contains_key(slot));
        for slot in slots {
            let own = self.state.assignments.get(&slot).map(|current| current.image.clone());
            let free = |image: &Path| !chosen.contains(image);
            let changes = |image: &Path| own.as_deref() != Some(image);
            let picked = self.pick(
                &slot,
                library,
                direction,
                &[
                    &|image| free(image) && !visible.contains(image),
                    &|image| free(image) && changes(image),
                    &free,
                    &changes,
                    &|_| true,
                ],
            );
            let Some(image) = picked else { continue };
            chosen.insert(image.clone());
            // Walking backwards moves the cursor instead of adding history.
            if direction == Direction::Forward {
                self.remember(&slot);
            }
            self.assign(slot, image);
        }
    }

    fn restore(&mut self, direction: Direction, library: &Library) {
        let visible = self.visible();
        let mut chosen = HashSet::new();
        let mut without_history = Vec::new();
        for slot in self.live.clone() {
            let mut history = self.history.remove(&slot).unwrap_or_default();
            let (from, to) = match direction {
                Direction::Forward => (&mut history.forward, &mut history.back),
                Direction::Backward => (&mut history.back, &mut history.forward),
            };
            let found = loop {
                match from.pop() {
                    Some(old)
                        if chosen.contains(&old.image) || !self.is_usable(&slot, &old, library) => {
                    }
                    other => break other,
                }
            };
            if found.is_some()
                && let Some(current) = self.state.assignments.get(&slot)
            {
                to.push(current.clone());
            }
            self.history.insert(slot.clone(), history);
            let Some(assignment) = found else {
                without_history.push(slot);
                continue;
            };
            chosen.insert(assignment.image.clone());
            self.state.assignments.insert(slot, assignment);
        }
        // Slots newer than the history stay as they are, unless they repeat.
        for slot in without_history {
            // Going forward also ends what the user chose meanwhile.
            let current = self.state.assignments.get(&slot).cloned();
            let ends = |current: &Assignment| current.manual && direction == Direction::Forward;
            if let Some(current) = current {
                if ends(&current) {
                    self.remember(&slot);
                } else if !chosen.contains(&current.image) {
                    chosen.insert(current.image);
                    continue;
                }
            }
            let free = |image: &Path| !chosen.contains(image);
            let unseen = |image: &Path| free(image) && !visible.contains(image);
            if let Some(image) =
                self.pick(&slot, library, Direction::Forward, &[&unseen, &free, &|_| true])
            {
                chosen.insert(image.clone());
                self.assign(slot, image);
            }
        }
    }

    /// Walks the order from the last image handed out and takes the first one
    /// that meets the earliest possible condition.
    fn pick(
        &mut self,
        slot: &Slot,
        library: &Library,
        direction: Direction,
        conditions: &[&dyn Fn(&Path) -> bool],
    ) -> Option<PathBuf> {
        let source = self.sources.get(slot);
        let images = library.pool(source);
        // Each source advances on its own, so that the general order does not
        // skip images.
        let own = source.filter(|_| !std::ptr::eq(images, library.images()));
        let key = own.and_then(position_key);
        let Position { seed, cursor } = match &key {
            None => Position { seed: self.state.seed, cursor: self.state.cursor.clone() },
            Some(key) => self.state.positions.get(key).cloned().unwrap_or_else(|| Position {
                seed: hash(&(self.state.seed, key)).max(1),
                cursor: None,
            }),
        };
        let order = self.sorted(images, seed);
        let cursor = cursor.as_deref().map(|image| self.key(seed, image));
        let (before, after) = match &cursor {
            Some(cursor) => (
                &order[..order.partition_point(|image| self.key(seed, image) < *cursor)],
                &order[order.partition_point(|image| self.key(seed, image) <= *cursor)..],
            ),
            None => (&order[..], &order[..]),
        };

        // Once every image has been shown, shuffle again. The new seed comes
        // from the old one so that `upcoming` sees the same future.
        let next_seed = match self.order {
            Order::Random => hash(&seed).max(1),
            Order::Sequential => seed,
        };
        let mut reshuffled = None;

        let mut result = None;
        for condition in conditions {
            let accept = |image: &&&Path| condition(image);
            result = match direction {
                Direction::Backward => before
                    .iter()
                    .rev()
                    .find(accept)
                    .or_else(|| order.iter().rev().find(accept))
                    .map(|image| (image.to_path_buf(), seed)),
                Direction::Forward => {
                    after.iter().find(accept).map(|image| (image.to_path_buf(), seed)).or_else(
                        || {
                            reshuffled
                                .get_or_insert_with(|| self.sorted(images, next_seed))
                                .iter()
                                .find(accept)
                                .map(|image| (image.to_path_buf(), next_seed))
                        },
                    )
                }
            };
            if result.is_some() {
                break;
            }
        }
        let (image, seed) = result?;
        let cursor = Some(image.clone());
        match key {
            Some(key) => {
                self.state.positions.insert(key, Position { seed, cursor });
            }
            // A fixed image has no order, and must not move the general one.
            None if own.is_some() => {}
            None => (self.state.seed, self.state.cursor) = (seed, cursor),
        }
        Some(image)
    }

    /// In random order images are sorted by a hash, so the position survives
    /// restarts and changes in the folders by storing just a seed and an image.
    fn key<'a>(&self, seed: u64, image: &'a Path) -> (u64, &'a Path) {
        match self.order {
            Order::Sequential => (0, image),
            Order::Random => (hash(&(seed, image)), image),
        }
    }

    fn sorted<'a>(&self, images: &'a [PathBuf], seed: u64) -> Vec<&'a Path> {
        let mut images: Vec<_> = images.iter().map(PathBuf::as_path).collect();
        if self.order == Order::Random {
            images.sort_by_cached_key(|image| self.key(seed, image));
        }
        images
    }

    fn visible(&self) -> HashSet<PathBuf> {
        self.wallpapers().into_iter().map(|(_, image)| image.to_owned()).collect()
    }

    fn assign(&mut self, slot: Slot, image: PathBuf) {
        self.state.assignments.insert(slot, Assignment { image, manual: false });
    }

    fn is_usable(&self, slot: &Slot, assignment: &Assignment, library: &Library) -> bool {
        let pool = library.pool(self.sources.get(slot));
        pool.is_empty()
            || is_in(pool, &assignment.image)
            || (assignment.manual && assignment.image.is_file())
    }

    fn note_recent(&mut self) {
        let visible = self.visible();
        let images: Vec<_> =
            self.wallpapers().iter().map(|(_, image)| image.to_path_buf()).collect();
        for image in images.into_iter().rev().filter(|image| !self.noted.contains(image)) {
            self.state.recent.retain(|old| *old != image);
            self.state.recent.insert(0, image);
        }
        self.state.recent.truncate(RECENT_LENGTH);
        self.noted = visible;
    }

    fn remember(&mut self, slot: &Slot) {
        let Some(current) = self.state.assignments.get(slot) else { return };
        let history = self.history.entry(slot.clone()).or_default();
        history.forward.clear();
        history.back.push(current.clone());
        if history.back.len() > HISTORY_LENGTH {
            history.back.remove(0);
        }
    }

    fn rename_monitor(&mut self, from: &MonitorId, to: &MonitorId) {
        let rename = |mut slot: Slot| {
            slot.rename_monitor(from, to);
            slot
        };
        let assignments = mem::take(&mut self.state.assignments);
        self.state.assignments = assignments.into_iter().map(|(s, a)| (rename(s), a)).collect();
        self.history =
            mem::take(&mut self.history).into_iter().map(|(s, h)| (rename(s), h)).collect();
        self.sources =
            mem::take(&mut self.sources).into_iter().map(|(s, a)| (rename(s), a)).collect();
        self.live = mem::take(&mut self.live).into_iter().map(rename).collect();
    }
}

/// The name under which the state keeps the position in a source.
fn position_key(source: &Source) -> Option<String> {
    match source {
        Source::Image(_) => None,
        Source::Folder(folder) => Some(format!("folder:{}", folder.display())),
        Source::Favorites => Some("favorites".into()),
    }
}

fn hash(value: &impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}
