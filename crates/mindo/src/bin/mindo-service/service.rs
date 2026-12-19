use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc,
        mpsc::{Receiver, RecvTimeoutError, Sender},
    },
    time::{Duration, Instant, SystemTime},
};

use mindo::{Display, Status, Wallpaper};
use mindo_core::{
    Cache, CacheError, Config, Engine, Interval, Library, Mode, MonitorInfo, Order, Place, Slot,
    Source, State, Target,
    cache::{Job, Report, Worker},
    files::{self, FileError},
    library::expand_home,
};
use zbus::Connection;

use crate::{
    bus::{self, Answer, Command, Reply, Row, SourceRequest},
    desktop::{self, PlacedMonitor},
    spanned::{self, Spanned},
    timer::Timer,
    watcher::Watcher,
};

/// Time the extension has to appear, or to come back, before doing without it.
const EXTENSION_GRACE: Duration = Duration::from_secs(5);
/// Groups the changes in the folders, such as when copying many images.
const RESCAN_DELAY: Duration = Duration::from_secs(2);
/// Groups the writes of the state when the interval is short.
const SAVE_DELAY: Duration = Duration::from_secs(30);
/// Keeps the thumbnails from competing with the start of the session.
const THUMBNAILS_DELAY: Duration = Duration::from_secs(30);
const THUMBNAIL: Target = Target::Thumbnail { size: 512 };

pub enum Event {
    Command(Command, Reply),
    /// The extension is drawing, with these workspaces and monitors.
    Layout {
        workspaces: u32,
        monitors: Vec<MonitorInfo>,
    },
    Locked(bool),
    Released,
    Prepared(Report),
    FoldersChanged,
    DisksChanged,
    MonitorsChanged,
    Variety(bool),
    Stop,
}

/// Where the wallpapers are shown.
enum Output {
    None,
    Extension,
    Spanned { spanned: Spanned, monitors: Vec<PlacedMonitor> },
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Next,
    Previous,
}

/// An image chosen by the user that is still being prepared.
struct PendingSet {
    slots: Vec<Slot>,
    /// Until the user changes it, and not just until the next change.
    fixed: bool,
    job: Job,
    reply: Reply,
}

/// Work left for later. Each field is the time at which it is due.
#[derive(Default)]
struct Deadlines {
    save: Option<Instant>,
    rescan: Option<Instant>,
    thumbnails: Option<Instant>,
    without_extension: Option<Instant>,
}

pub struct Service {
    bus: Connection,
    config_path: PathBuf,
    state_path: PathBuf,

    config: Config,
    /// Why the configuration file could not be read.
    config_error: Option<String>,
    engine: Engine,
    library: Library,
    /// Images that could not be decoded, with their size and date.
    damaged: HashMap<PathBuf, Option<(u64, SystemTime)>>,
    watcher: Option<Watcher>,

    cache: Arc<Cache>,
    worker: Worker,
    /// Jobs of images needed soon that have not finished.
    requested: HashSet<Job>,
    /// The next change, prepared in advance.
    upcoming: Vec<Job>,
    pending_sets: Vec<PendingSet>,
    storage_error: Option<String>,

    output: Output,
    /// What was last sent to the output.
    sent: Vec<Row>,
    timer: Timer,
    locked: bool,
    variety: bool,
    /// Whether to tell that the status may be different.
    touched: bool,
    deadlines: Deadlines,
}

impl Service {
    pub fn new(bus: Connection, events: Sender<Event>) -> Result<Self, Box<dyn std::error::Error>> {
        let home = "cannot find the home folder";
        let config_path = files::config_file().ok_or(home)?;
        let state_path = files::state_file().ok_or(home)?;
        let cache_dir = files::cache_dir().ok_or(home)?;

        let (config, config_error) = match Config::load(&config_path) {
            Ok(config) => (config, None),
            Err(error) => {
                eprintln!("{error}");
                (Config::default(), Some(error.to_string()))
            }
        };
        let engine = Engine::new(config.mode, config.order, load_state(&state_path)?);
        let cache = Arc::new(Cache::open(&cache_dir, config.cache_limit_bytes())?);
        let prepared = events.clone();
        let worker = Worker::new(Arc::clone(&cache), 1, move |report| {
            let _ = prepared.send(Event::Prepared(report));
        })?;
        let watcher = Watcher::new(events)
            .inspect_err(|error| eprintln!("changes in the folders will go unnoticed: {error}"))
            .ok();

        let now = Instant::now();
        let mut service = Self {
            bus,
            config_path,
            state_path,
            timer: Timer::new(config.interval.as_duration()),
            config,
            config_error,
            engine,
            library: Library::default(),
            damaged: HashMap::new(),
            watcher,
            cache,
            worker,
            requested: HashSet::new(),
            upcoming: Vec::new(),
            pending_sets: Vec::new(),
            storage_error: None,
            output: Output::None,
            sent: Vec::new(),
            locked: false,
            variety: false,
            touched: false,
            deadlines: Deadlines {
                without_extension: Some(now + EXTENSION_GRACE),
                ..Deadlines::default()
            },
        };
        service.rescan();
        service.engine.set_sources(sources_of(&service.config), &service.library);
        Ok(service)
    }

    /// Returns when the service has to end.
    pub fn run(mut self, inbox: &Receiver<Event>) {
        loop {
            let event = match self.next_deadline() {
                Some(deadline) => {
                    inbox.recv_timeout(deadline.saturating_duration_since(Instant::now()))
                }
                None => inbox.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match event {
                Ok(Event::Stop) | Err(RecvTimeoutError::Disconnected) => break,
                Ok(event) => self.handle(event),
                Err(RecvTimeoutError::Timeout) => {}
            }
            self.do_what_is_due();
            self.update_timer();
            if std::mem::take(&mut self.touched) {
                bus::send_changed(&self.bus);
            }
        }
        self.save_state();
        // Dropping the output restores the user's wallpaper.
    }

    fn handle(&mut self, event: Event) {
        self.touched |= !matches!(
            event,
            Event::Command(Command::GetStatus, _)
                | Event::Prepared(_)
                | Event::FoldersChanged
                | Event::DisksChanged
        );
        match event {
            Event::Command(command, reply) => self.execute(command, reply),
            Event::Layout { workspaces, monitors } => {
                self.deadlines.without_extension = None;
                self.output = Output::Extension;
                // In case a previous run was killed while it was spanned.
                spanned::restore(self.state_dir());
                self.engine.set_layout(workspaces, &monitors, &self.library);
                self.keep_renamed_places();
                self.save_later();
                // The extension may be starting, so it needs an answer even if
                // nothing has changed.
                self.sent.clear();
                self.publish();
            }
            Event::Locked(locked) => self.locked = locked,
            Event::Released => {
                if matches!(self.output, Output::Extension) {
                    self.output = Output::None;
                    self.locked = false;
                    self.deadlines.without_extension = Some(Instant::now() + EXTENSION_GRACE);
                }
            }
            Event::Prepared(report) => self.prepared(report),
            Event::FoldersChanged => self.rescan_later(),
            Event::DisksChanged => {
                if self.is_incomplete() {
                    self.rescan_later();
                }
            }
            Event::MonitorsChanged => {
                if matches!(self.output, Output::Spanned { .. }) {
                    self.show_without_extension();
                }
            }
            Event::Variety(running) => {
                if running && !self.variety {
                    eprintln!("{VARIETY_WARNING}");
                    bus::notify(&self.bus, "Variety is also running", VARIETY_WARNING);
                }
                self.variety = running;
            }
            Event::Stop => {}
        }
    }

    fn next_deadline(&self) -> Option<Instant> {
        let Deadlines { save, rescan, thumbnails, without_extension } = self.deadlines;
        [save, rescan, thumbnails, without_extension, self.timer.deadline()]
            .into_iter()
            .flatten()
            .min()
    }

    fn do_what_is_due(&mut self) {
        let now = Instant::now();
        let is_due = |deadline: &mut Option<Instant>| deadline.take_if(|at| *at <= now).is_some();
        if is_due(&mut self.deadlines.rescan) {
            self.rescan();
        }
        if is_due(&mut self.deadlines.without_extension) {
            self.show_without_extension();
        }
        if is_due(&mut self.deadlines.thumbnails) {
            self.cache.prune(&self.library);
            let images: BTreeSet<_> = self.library.every_image().cloned().collect();
            let images = images.into_iter();
            self.worker.fill(images.map(|image| Job { image, targets: vec![THUMBNAIL] }));
        }
        if self.timer.deadline().is_some_and(|at| at <= now) {
            self.timer.restart(self.config.interval.as_duration(), now);
            self.touched = true;
            let _ = self.change(Direction::Next);
        }
        if is_due(&mut self.deadlines.save) {
            self.save_state();
        }
    }

    fn update_timer(&mut self) {
        let running = !self.engine.state().paused
            && !self.locked
            && !self.library.is_empty()
            && !matches!(self.output, Output::None);
        self.timer.set_running(running, Instant::now());
    }

    // --- Commands ---

    fn execute(&mut self, command: Command, reply: Reply) {
        let answer = match command {
            Command::Next => self.change(Direction::Next),
            Command::Previous => self.change(Direction::Previous),
            Command::Pause => self.set_paused(true),
            Command::Resume => self.set_paused(false),
            Command::Toggle => self.set_paused(!self.engine.state().paused),
            Command::SetInterval(text) => text
                .parse::<Interval>()
                .map_err(|error| error.to_string())
                .and_then(|interval| self.edit_config(|config| config.interval = interval)),
            Command::SetMode(text) => text
                .parse::<Mode>()
                .map_err(|error| error.to_string())
                .and_then(|mode| self.edit_config(|config| config.mode = mode)),
            Command::SetOrder(text) => match text.as_str() {
                "random" => self.edit_config(|config| config.order = Order::Random),
                "sequential" => self.edit_config(|config| config.order = Order::Sequential),
                _ => Err(format!("unknown order \"{text}\": use random or sequential")),
            },
            Command::SetPickerBlur(blur) => self.edit_config(|config| config.picker_blur = blur),
            Command::AddFolder(folder) => self.add_folder(Path::new(&folder)),
            Command::RemoveFolder(folder) => self.remove_folder(Path::new(&folder)),
            Command::GetStatus => {
                serde_json::to_string(&self.status()).map_err(|error| error.to_string())
            }
            Command::SetWallpaper { image, workspace, monitor } => {
                // The answer waits until the image is known to be valid.
                match self.find_slots(workspace, monitor.as_deref()) {
                    Ok(slots) => self.prepare_set(slots, image.into(), false, reply),
                    Err(error) => answer_with(&reply, Err(error)),
                }
                return;
            }
            Command::SetPlace { source, workspace, monitor } => {
                match (self.find_slots(workspace, monitor.as_deref()), source) {
                    (Err(error), _) => Err(error),
                    (Ok(slots), SourceRequest::Image(image)) => {
                        return self.prepare_set(slots, image.into(), true, reply);
                    }
                    (Ok(slots), source) => self.set_place(&slots, source),
                }
            }
            Command::SetFavorite { image, favorite } => self.set_favorite(image.into(), favorite),
        };
        answer_with(&reply, answer);
    }

    fn change(&mut self, direction: Direction) -> Answer {
        self.check_output()?;
        if self.is_incomplete() {
            // The folder may be back.
            self.rescan();
        }
        if self.library.is_empty() {
            return Err(self.nothing_to_show());
        }
        match direction {
            Direction::Next => self.engine.next(&self.library),
            Direction::Previous => self.engine.previous(&self.library),
        };
        self.storage_error = None;
        self.timer.restart(self.config.interval.as_duration(), Instant::now());
        self.save_later();
        self.publish();
        Ok(String::new())
    }

    fn set_paused(&mut self, paused: bool) -> Answer {
        if paused != self.engine.state().paused {
            self.engine.set_paused(paused);
            self.timer.restart(self.config.interval.as_duration(), Instant::now());
            self.save_state();
        }
        Ok(String::new())
    }

    fn add_folder(&mut self, folder: &Path) -> Answer {
        if !folder.is_absolute() {
            return Err(format!("{} is not an absolute path", folder.display()));
        }
        fs::read_dir(folder).map_err(|e| format!("cannot read {}: {e}", folder.display()))?;
        self.edit_config(|config| {
            if !config.folders.iter().any(|known| is_same_folder(known, folder)) {
                config.folders.push(folder.into());
            }
        })
    }

    fn remove_folder(&mut self, folder: &Path) -> Answer {
        let is_it = |known: &PathBuf| is_same_folder(known, folder);
        if !self.config.folders.iter().any(is_it) {
            return Err(format!("{} is not in the list", folder.display()));
        }
        self.edit_config(|config| config.folders.retain(|known| !is_it(known)))
    }

    fn set_place(&mut self, slots: &[Slot], source: SourceRequest) -> Answer {
        let source = match source {
            SourceRequest::General => None,
            SourceRequest::Image(image) => Some(Source::Image(image.into())),
            SourceRequest::Folder(folder) => {
                let folder = PathBuf::from(folder);
                if !folder.is_absolute() {
                    return Err(format!("{} is not an absolute path", folder.display()));
                }
                let found = Library::scan(std::slice::from_ref(&folder));
                if found.is_empty() {
                    let problem = found.problems().first().map(|p| p.message.as_str());
                    let problem = problem.unwrap_or("it has no images");
                    return Err(format!("cannot use {}: {problem}", folder.display()));
                }
                Some(Source::Folder(folder))
            }
            SourceRequest::Favorites if self.config.favorites.is_empty() => {
                return Err("there are no favorites yet".into());
            }
            SourceRequest::Favorites => Some(Source::Favorites),
        };
        self.edit_config(|config| {
            config.places.retain(|place| !slots.contains(&place.slot));
            if let Some(source) = source {
                let place = |slot: &Slot| Place { slot: slot.clone(), source: source.clone() };
                config.places.extend(slots.iter().map(place));
            }
        })
    }

    fn set_favorite(&mut self, image: PathBuf, favorite: bool) -> Answer {
        if favorite && (!image.is_absolute() || !image.is_file()) {
            return Err(format!("{} is not a file", image.display()));
        }
        self.edit_config(|config| {
            config.favorites.retain(|known| expand_home(known) != image);
            if favorite {
                config.favorites.push(image);
            }
        })
    }

    /// A monitor may get another identity, and its places go with it.
    fn keep_renamed_places(&mut self) {
        if self.config_error.is_some() || *self.engine.sources() == sources_of(&self.config) {
            return;
        }
        let sources = self.engine.sources().clone();
        let places = sources.into_iter().map(|(slot, source)| Place { slot, source }).collect();
        if let Err(error) = self.edit_config(|config| config.places = places) {
            eprintln!("{error}");
        }
    }

    /// Starts from the file, to respect what the user wrote in it meanwhile.
    fn edit_config(&mut self, edit: impl FnOnce(&mut Config)) -> Answer {
        let mut config = Config::load(&self.config_path).map_err(|error| error.to_string())?;
        edit(&mut config);
        config.save(&self.config_path).map_err(|error| error.to_string())?;
        self.config_error = None;

        let old = std::mem::replace(&mut self.config, config);
        self.cache.set_limit(self.config.cache_limit_bytes());
        self.engine.set_order(self.config.order);
        if old.interval != self.config.interval {
            self.timer.restart(self.config.interval.as_duration(), Instant::now());
        }
        let has_new_places = old.places != self.config.places;
        if has_new_places
            || old.folders != self.config.folders
            || old.favorites != self.config.favorites
        {
            self.rescan();
        }
        if has_new_places {
            self.engine.set_sources(sources_of(&self.config), &self.library);
        }
        if old.mode != self.config.mode {
            self.engine.set_mode(self.config.mode, &self.library);
            if !matches!(self.output, Output::Extension) {
                self.show_without_extension();
            }
        }
        self.save_later();
        self.publish();
        Ok(String::new())
    }

    fn find_slots(
        &self,
        workspace: Option<u32>,
        connector: Option<&str>,
    ) -> Result<Vec<Slot>, String> {
        self.check_output()?;
        let mode = self.engine.mode();
        if mode == Mode::Workspace && connector.is_some() {
            return Err("in workspace mode every monitor shows the same wallpaper".into());
        }
        if mode == Mode::Monitor && workspace.is_some() {
            return Err("in monitor mode every workspace shows the same wallpaper".into());
        }
        let monitor = match connector {
            Some(connector) => Some(
                self.engine
                    .monitor_at(connector)
                    .ok_or_else(|| format!("there is no monitor \"{connector}\""))?,
            ),
            None => None,
        };
        let matches = |slot: &&Slot| {
            workspace.is_none_or(|workspace| slot.workspace() == Some(workspace))
                && monitor.is_none_or(|monitor| slot.monitor() == Some(monitor))
        };
        let slots: Vec<_> = self.engine.slots().iter().filter(matches).cloned().collect();
        match workspace {
            Some(workspace) if slots.is_empty() => {
                Err(format!("there is no workspace {workspace}"))
            }
            _ => Ok(slots),
        }
    }

    fn prepare_set(&mut self, slots: Vec<Slot>, image: PathBuf, fixed: bool, reply: Reply) {
        if !image.is_absolute() || !image.is_file() {
            return answer_with(&reply, Err(format!("{} is not a file", image.display())));
        }
        let mut targets = Vec::new();
        for target in slots.iter().flat_map(|slot| self.engine.targets(slot)) {
            if !targets.contains(&target) {
                targets.push(target);
            }
        }
        let job = Job { image, targets };
        self.request([job.clone()]);
        self.pending_sets.push(PendingSet { slots, fixed, job, reply });
    }

    fn status(&self) -> Status {
        let wallpapers = self.engine.wallpapers().into_iter().map(|(slot, image)| Wallpaper {
            workspace: slot.workspace(),
            monitor: slot
                .monitor()
                .map(|id| self.engine.connector_of(id).unwrap_or(id.as_str()).to_owned()),
            image: image.display().to_string(),
            source: self.engine.sources().get(slot).cloned(),
        });
        let next_change = self.timer.deadline().map(|deadline| {
            deadline.saturating_duration_since(Instant::now()).as_secs_f64().ceil() as u64
        });
        Status {
            mode: self.config.mode,
            paused: self.engine.state().paused,
            interval: self.config.interval,
            order: self.config.order,
            next_change_seconds: next_change,
            display: match self.output {
                Output::None => Display::None,
                Output::Extension => Display::Extension,
                Output::Spanned { .. } => Display::Spanned,
            },
            folders: texts(&self.config.folders),
            images: self.library.images().len(),
            wallpapers: wallpapers.collect(),
            warnings: self.warnings(),
            picker_blur: self.config.picker_blur,
            favorites: texts(&self.config.favorites),
            recent: texts(self.engine.recent()),
        }
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.variety {
            warnings.push(VARIETY_WARNING.to_owned());
        }
        warnings.extend(self.config_error.clone());
        warnings.extend(self.storage_error.clone());
        if self.library.is_empty() {
            warnings.push(self.nothing_to_show());
        } else if matches!(self.output, Output::None) && self.deadlines.without_extension.is_none()
        {
            warnings.push(NO_EXTENSION.to_owned());
        }
        for problem in self.library.problems() {
            warnings.push(format!("cannot read {}: {}", problem.path.display(), problem.message));
        }
        let mut damaged: Vec<_> = self.damaged.keys().collect();
        damaged.sort();
        for image in damaged {
            warnings.push(format!("{} is not a valid image", image.display()));
        }
        warnings
    }

    fn check_output(&self) -> Result<(), String> {
        if matches!(self.output, Output::None) { Err(NO_EXTENSION.into()) } else { Ok(()) }
    }

    fn nothing_to_show(&self) -> String {
        if self.config.folders.is_empty() {
            "there are no folders: add one with \"mindo folder add PATH\"".into()
        } else {
            "there are no images in the folders".into()
        }
    }

    // --- Images ---

    fn rescan_later(&mut self) {
        self.deadlines.rescan.get_or_insert(Instant::now() + RESCAN_DELAY);
    }

    /// Whether part of the folders could not be read, as when a disk is not
    /// mounted.
    fn is_incomplete(&self) -> bool {
        !self.config.folders.is_empty()
            && (self.library.is_empty() || !self.library.problems().is_empty())
    }

    fn rescan(&mut self) {
        let Config { folders, places, favorites, .. } = &self.config;
        let sources = places.iter().map(|place| &place.source);
        let mut library = Library::scan_with(folders, sources, favorites);
        // A file that has changed deserves another chance.
        self.damaged.retain(|image, stamp| *stamp == file_stamp(image) && library.contains(image));
        for image in self.damaged.keys() {
            library.remove(image);
        }
        for problem in library.problems() {
            if !self.library.problems().contains(problem) {
                eprintln!("cannot read {}: {}", problem.path.display(), problem.message);
            }
        }
        let folders = library.folders();
        if self.watcher.as_mut().is_some_and(|watcher| watcher.set_folders(folders)) {
            // Something may have changed just before starting to watch.
            self.rescan_later();
        }

        let changed = !library.has_same_images(&self.library);
        self.library = library;
        if changed {
            self.deadlines.thumbnails = Some(Instant::now() + THUMBNAILS_DELAY);
            self.touched = true;
            self.engine.set_sources(sources_of(&self.config), &self.library);
            self.save_later();
            if matches!(self.output, Output::None) && self.deadlines.without_extension.is_none() {
                self.show_without_extension();
            }
            self.publish();
        }
    }

    /// Sends the current wallpapers to the screen, or asks for the ones that
    /// are not ready and tries again when they are.
    fn publish(&mut self) {
        if matches!(self.output, Output::None) {
            return;
        }
        let mut rows = Vec::new();
        let mut missing: Vec<Job> = Vec::new();
        for place in self.engine.placements() {
            match self.cache.lookup(&place.image, place.target) {
                Ok(Some(file)) => {
                    let file = file.to_string_lossy().into_owned();
                    rows.push((place.workspace, place.connector, file));
                }
                // If it is gone, preparing it will tell.
                Ok(None) | Err(_) => add_target(&mut missing, place.image, place.target),
            }
        }
        // When the cache cannot be written, show at least what there is.
        if !missing.is_empty() && self.storage_error.is_none() {
            self.request(missing);
            return;
        }
        if !rows.is_empty() && rows != self.sent {
            self.touched = true;
            self.show(&rows);
            self.sent = rows;
        }
        self.prepare_upcoming();
    }

    fn show(&mut self, rows: &[Row]) {
        match &self.output {
            Output::None => {}
            Output::Extension => {
                if let Err(error) = bus::send_wallpapers(&self.bus, rows) {
                    eprintln!("cannot send the wallpapers: {error}");
                }
            }
            Output::Spanned { spanned, monitors } => {
                let file_of = |connector: &str| {
                    rows.iter().find(|row| row.1 == connector).map(|row| PathBuf::from(&row.2))
                };
                spanned.show(spanned::canvas(monitors, file_of));
            }
        }
    }

    fn prepare_upcoming(&mut self) {
        let mut jobs = Vec::new();
        for (slot, image) in self.engine.upcoming(&self.library) {
            for target in self.engine.targets(&slot) {
                add_target(&mut jobs, image.clone(), target);
            }
        }
        self.upcoming.clone_from(&jobs);
        self.protect_files();
        if self.storage_error.is_none() {
            self.request(jobs);
        }
    }

    /// Keeps the cache from removing the current images and the next ones.
    fn protect_files(&self) {
        let mut files: Vec<_> = self.sent.iter().map(|row| PathBuf::from(&row.2)).collect();
        for job in &self.upcoming {
            files.extend(
                job.targets.iter().filter_map(|&t| self.cache.lookup(&job.image, t).ok().flatten()),
            );
        }
        self.cache.set_in_use(&files);
    }

    fn request(&mut self, jobs: impl IntoIterator<Item = Job>) {
        let new = jobs.into_iter().filter(|job| self.requested.insert(job.clone()));
        let new: Vec<_> = new.collect();
        if !new.is_empty() {
            self.worker.request(new);
        }
    }

    fn prepared(&mut self, report: Report) {
        let Report { job, result } = report;
        let was_requested = self.requested.remove(&job);
        let (waiting, rest) =
            std::mem::take(&mut self.pending_sets).into_iter().partition(|set| set.job == job);
        self.pending_sets = rest;
        for set in waiting {
            self.finish_set(set, result.as_ref());
        }

        match result {
            Ok(_) if !was_requested => {}
            Ok(_) => {
                self.storage_error = None;
                if self.upcoming.contains(&job) {
                    self.protect_files();
                }
                if self.is_showing(&job.image) {
                    self.publish();
                }
            }
            Err(error) => self.handle_failure(&job.image, &error),
        }
    }

    fn finish_set(&mut self, set: PendingSet, result: Result<&Vec<PathBuf>, &CacheError>) {
        let answer = match result {
            Err(error) => Err(error.to_string()),
            Ok(_) if set.fixed => {
                let image = set.job.image.to_string_lossy().into_owned();
                self.set_place(&set.slots, SourceRequest::Image(image))
            }
            Ok(_) => set
                .slots
                .iter()
                .try_for_each(|slot| self.engine.set(slot, &set.job.image))
                .map(|()| String::new())
                .map_err(|error| error.to_string()),
        };
        if answer.is_ok() {
            self.timer.restart(self.config.interval.as_duration(), Instant::now());
            self.save_state();
        }
        answer_with(&set.reply, answer);
    }

    fn handle_failure(&mut self, image: &Path, error: &CacheError) {
        let message = error.to_string();
        match error {
            CacheError::Storage { .. } => {
                if self.storage_error.as_ref() != Some(&message) {
                    eprintln!("{message}");
                    self.storage_error = Some(message);
                    self.publish();
                }
                return;
            }
            CacheError::Source { .. } => {
                // Either the file is gone or its whole disk is. The folders
                // tell which: with no images at all, everything is kept.
                self.rescan();
                if self.library.is_empty() {
                    return;
                }
            }
            CacheError::Damaged { .. } => {}
        }
        eprintln!("{message}");
        if self.library.contains(image) {
            self.damaged.insert(image.into(), file_stamp(image));
            self.library.remove(image);
        }
        self.engine.forget(image);
        self.engine.refresh(&self.library);
        self.save_later();
        self.publish();
    }

    fn is_showing(&self, image: &Path) -> bool {
        self.engine.wallpapers().iter().any(|(_, shown)| *shown == image)
    }

    // --- Output ---

    /// Monitor mode is the only one GNOME can show by itself.
    fn show_without_extension(&mut self) {
        self.deadlines.without_extension = None;
        if self.config.mode != Mode::Monitor || self.library.is_empty() {
            self.output = Output::None;
            spanned::restore(self.state_dir());
            return;
        }
        let monitors = match desktop::monitors(&self.bus) {
            Ok(monitors) => monitors,
            Err(error) => {
                eprintln!("cannot read the monitors: {error}");
                return;
            }
        };
        match &mut self.output {
            Output::Spanned { monitors: current, .. } => *current = monitors.clone(),
            _ => match Spanned::start(self.state_dir()) {
                Ok(spanned) => {
                    self.output = Output::Spanned { spanned, monitors: monitors.clone() }
                }
                Err(error) => return eprintln!("cannot start a thread: {error}"),
            },
        }
        let infos: Vec<_> = monitors.into_iter().map(|monitor| monitor.info).collect();
        self.engine.set_layout(1, &infos, &self.library);
        self.keep_renamed_places();
        // The place of the monitors may have changed, and not the images.
        self.sent.clear();
        self.save_later();
        self.publish();
    }

    fn state_dir(&self) -> &Path {
        self.state_path.parent().unwrap_or(Path::new("/"))
    }

    // --- State ---

    fn save_later(&mut self) {
        self.deadlines.save.get_or_insert(Instant::now() + SAVE_DELAY);
    }

    fn save_state(&mut self) {
        self.deadlines.save = None;
        if let Err(error) = self.engine.state().save(&self.state_path) {
            eprintln!("{error}");
        }
    }
}

const NO_EXTENSION: &str = "the GNOME Shell extension is not active, \
    and without it only monitor mode works";
const VARIETY_WARNING: &str = "Variety also changes the wallpaper. \
    Close it, or turn off its automatic changes, so that they do not compete.";

/// A damaged file is set aside: losing the position in the order is better
/// than not working.
fn load_state(path: &Path) -> Result<State, FileError> {
    match State::load(path) {
        Err(error @ FileError::Invalid { .. }) => {
            eprintln!("{error}");
            let mut aside = path.to_owned().into_os_string();
            aside.push(".damaged");
            fs::rename(path, &aside)
                .map_err(|source| FileError::Write { path: path.into(), source })?;
            Ok(State::default())
        }
        result => result,
    }
}

fn sources_of(config: &Config) -> BTreeMap<Slot, Source> {
    config.places.iter().map(|place| (place.slot.clone(), place.source.clone())).collect()
}

fn texts(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|path| path.display().to_string()).collect()
}

fn is_same_folder(known: &Path, folder: &Path) -> bool {
    let known = expand_home(known);
    known == folder || fs::canonicalize(known).is_ok_and(|real| real == folder)
}

fn answer_with(reply: &Reply, answer: Answer) {
    // It fails if the client did not wait.
    let _ = reply.try_send(answer);
}

fn add_target(jobs: &mut Vec<Job>, image: PathBuf, target: Target) {
    match jobs.iter_mut().find(|job| job.image == image) {
        Some(job) if job.targets.contains(&target) => {}
        Some(job) => job.targets.push(target),
        None => jobs.push(Job { image, targets: vec![target] }),
    }
}

fn file_stamp(path: &Path) -> Option<(u64, SystemTime)> {
    let metadata = fs::metadata(path).ok()?;
    Some((metadata.len(), metadata.modified().ok()?))
}
