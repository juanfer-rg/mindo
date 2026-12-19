//! Images already fitted to each monitor, and thumbnails.
//!
//! The file name holds everything that identifies an entry: a hash of the
//! original's path, the target, and a hash of the original's size and date.
//! There is no index to damage, and a modified original simply has another name.

mod compose;
mod render;
mod worker;

use std::{
    collections::{HashMap, HashSet},
    fmt, fs,
    hash::{DefaultHasher, Hash, Hasher},
    io,
    path::{Path, PathBuf},
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, SystemTime},
};

use crate::library::Library;
pub use compose::{Part, compose};
pub use worker::{Job, Report, Worker};

/// Increase it when the result of rendering changes.
const FORMAT_VERSION: u32 = 1;
/// How precise "least recently used" is. Avoids touching files all the time.
const TOUCH_INTERVAL: Duration = Duration::from_secs(600);
/// Temporary files older than this were left by a crash.
const STALE_TEMPORARY: Duration = Duration::from_secs(3600);

/// What an image is prepared for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// Covers the monitor and is cropped around the centre, like the `zoom`
    /// option of GNOME. Smaller originals are cropped but not enlarged.
    Wallpaper { width: u32, height: u32 },
    /// The whole image, inside a square of this size.
    Thumbnail { size: u32 },
}

impl fmt::Display for Target {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::Wallpaper { width, height } => write!(f, "{width}x{height}"),
            Self::Thumbnail { size } => write!(f, "t{size}"),
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum CacheError {
    /// The original is missing or cannot be read.
    #[error("cannot read {path}: {source}")]
    Source { path: PathBuf, source: io::Error },
    /// The original is not a valid image. The library should drop it.
    #[error("cannot decode {path}: {message}")]
    Damaged { path: PathBuf, message: String },
    /// The cache itself failed, for example because the disk is full.
    #[error("cannot write to the cache in {path}: {source}")]
    Storage { path: PathBuf, source: io::Error },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub wallpapers: usize,
    pub wallpaper_bytes: u64,
    pub thumbnails: usize,
    pub thumbnail_bytes: u64,
}

impl Stats {
    pub fn bytes(&self) -> u64 {
        self.wallpaper_bytes + self.thumbnail_bytes
    }
}

/// Can be shared between threads: the lock is never held while rendering.
#[derive(Debug)]
pub struct Cache {
    dir: PathBuf,
    index: Mutex<Index>,
}

#[derive(Debug)]
struct Index {
    entries: HashMap<String, Entry>,
    bytes: u64,
    limit: u64,
    in_use: HashSet<String>,
}

#[derive(Clone, Copy, Debug)]
struct Entry {
    bytes: u64,
    last_used: SystemTime,
}

impl Cache {
    pub fn open(dir: &Path, limit: u64) -> Result<Self, CacheError> {
        let storage = |source| CacheError::Storage { path: dir.into(), source };
        fs::create_dir_all(dir).map_err(storage)?;
        let mut index = Index { entries: HashMap::new(), bytes: 0, limit, in_use: HashSet::new() };
        for file in fs::read_dir(dir).map_err(storage)? {
            let file = file.map_err(storage)?;
            let (Ok(name), Ok(metadata)) = (file.file_name().into_string(), file.metadata()) else {
                continue;
            };
            let last_used = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
            if name.ends_with(".tmp") {
                if last_used.elapsed().is_ok_and(|age| age > STALE_TEMPORARY) {
                    let _ = fs::remove_file(file.path());
                }
            } else if is_entry_name(&name) && metadata.is_file() {
                index.insert(name, Entry { bytes: metadata.len(), last_used });
            }
        }
        let cache = Self { dir: dir.into(), index: Mutex::new(index) };
        cache.evict(&mut cache.lock());
        Ok(cache)
    }

    /// The prepared file, if there is one for the current original.
    pub fn lookup(&self, image: &Path, target: Target) -> Result<Option<PathBuf>, CacheError> {
        Ok(self.find(&Name::new(image, target)?))
    }

    /// Returns a file for each target, rendering the ones that are missing. It
    /// blocks: graphical programs and services should use a `Worker`.
    pub fn prepare(&self, image: &Path, targets: &[Target]) -> Result<Vec<PathBuf>, CacheError> {
        let names = targets.iter().map(|&t| Name::new(image, t)).collect::<Result<Vec<_>, _>>()?;
        let mut files: Vec<_> = names.iter().map(|name| self.find(name)).collect();
        let missing: Vec<_> = (0..targets.len()).filter(|&i| files[i].is_none()).collect();
        if !missing.is_empty() {
            let wanted: Vec<_> = missing.iter().map(|&i| targets[i]).collect();
            for (&i, content) in missing.iter().zip(render::render(image, &wanted)?) {
                files[i] = Some(self.store(&names[i], &content)?);
            }
        }
        Ok(files.into_iter().flatten().collect())
    }

    /// Whether more wallpapers fit without removing others. Filling the cache
    /// beyond this point would only replace one image with another.
    pub fn has_room(&self) -> bool {
        let index = self.lock();
        index.bytes < index.limit / 100 * 98
    }

    /// Protects the images on display, and the ones about to be, from being
    /// removed to make room. Replaces the previous list.
    pub fn set_in_use(&self, files: &[PathBuf]) {
        let names = files.iter().filter_map(|f| Some(f.file_name()?.to_str()?.to_owned()));
        self.lock().in_use = names.collect();
    }

    pub fn set_limit(&self, limit: u64) {
        let mut index = self.lock();
        index.limit = limit;
        self.evict(&mut index);
    }

    /// Removes what belongs to images that are no longer in the library. Does
    /// nothing if part of it could not be read: its disk may be unmounted.
    pub fn prune(&self, library: &Library) {
        if !library.problems().is_empty() {
            return;
        }
        let known: HashSet<_> = library.images().iter().map(|image| path_hash(image)).collect();
        self.remove_where(&mut self.lock(), |name| !known.contains(&name[..16]));
    }

    pub fn stats(&self) -> Stats {
        let mut stats = Stats::default();
        for (name, entry) in &self.lock().entries {
            if is_thumbnail(name) {
                stats.thumbnails += 1;
                stats.thumbnail_bytes += entry.bytes;
            } else {
                stats.wallpapers += 1;
                stats.wallpaper_bytes += entry.bytes;
            }
        }
        stats
    }

    fn lock(&self) -> MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, name: &Name) -> Option<PathBuf> {
        let path = self.dir.join(&name.full);
        // Another process may have added or removed the file.
        let metadata = fs::metadata(&path).ok();
        let mut index = self.lock();
        let Some(metadata) = metadata else {
            index.remove(&name.full);
            return None;
        };
        let now = SystemTime::now();
        let mut last_used = metadata.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if now.duration_since(last_used).is_ok_and(|age| age > TOUCH_INTERVAL) {
            let _ = fs::File::open(&path).and_then(|file| file.set_modified(now));
            last_used = now;
        }
        index.insert(name.full.clone(), Entry { bytes: metadata.len(), last_used });
        Some(path)
    }

    fn store(&self, name: &Name, content: &[u8]) -> Result<PathBuf, CacheError> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);

        let path = self.dir.join(&name.full);
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let temporary = self.dir.join(format!("{}.{unique}.tmp", std::process::id()));
        // The user may have emptied ~/.cache while Mindo was running.
        fs::create_dir_all(&self.dir)
            .and_then(|()| fs::write(&temporary, content))
            .and_then(|()| fs::rename(&temporary, &path))
            .map_err(|source| {
                let _ = fs::remove_file(&temporary);
                CacheError::Storage { path: self.dir.clone(), source }
            })?;

        let mut index = self.lock();
        let entry = Entry { bytes: content.len() as u64, last_used: SystemTime::now() };
        index.insert(name.full.clone(), entry);
        // Versions made from an older original.
        self.remove_where(&mut index, |other| {
            other.starts_with(&name.prefix) && other != name.full
        });
        self.evict(&mut index);
        Ok(path)
    }

    /// Wallpapers go first: thumbnails are small and the selector needs all of
    /// them. The newest entry stays even if it is over the limit by itself.
    fn evict(&self, index: &mut Index) {
        if index.bytes <= index.limit {
            return;
        }
        let mut oldest: Vec<_> = index
            .entries
            .iter()
            .filter(|(name, _)| !index.in_use.contains(*name))
            .map(|(name, entry)| (is_thumbnail(name), entry.last_used, name.clone()))
            .collect();
        oldest.sort_unstable();
        let newest = oldest.iter().map(|(_, last_used, _)| *last_used).max();
        for (_, last_used, name) in oldest {
            if index.bytes <= index.limit {
                break;
            }
            if Some(last_used) != newest {
                self.delete(index, &name);
            }
        }
    }

    fn remove_where(&self, index: &mut Index, condition: impl Fn(&str) -> bool) {
        let names: Vec<_> = index
            .entries
            .keys()
            .filter(|name| condition(name) && !index.in_use.contains(*name))
            .cloned()
            .collect();
        for name in names {
            self.delete(index, &name);
        }
    }

    fn delete(&self, index: &mut Index, name: &str) {
        match fs::remove_file(self.dir.join(name)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {}
            _ => index.remove(name),
        }
    }
}

impl Index {
    fn insert(&mut self, name: String, entry: Entry) {
        self.bytes += entry.bytes;
        if let Some(old) = self.entries.insert(name, entry) {
            self.bytes -= old.bytes;
        }
    }

    fn remove(&mut self, name: &str) {
        if let Some(old) = self.entries.remove(name) {
            self.bytes -= old.bytes;
        }
    }
}

/// The prepared file, if there is one, without opening the cache: for programs
/// that only read what the service prepares.
pub fn find_prepared(
    dir: &Path,
    image: &Path,
    target: Target,
) -> Result<Option<PathBuf>, CacheError> {
    let path = dir.join(Name::new(image, target)?.full);
    Ok(path.is_file().then_some(path))
}

/// Prepares one image without keeping it. Returns a JPEG.
pub fn render_once(image: &Path, target: Target) -> Result<Vec<u8>, CacheError> {
    Ok(render::render(image, &[target])?.swap_remove(0))
}

/// `<path hash>-<target>-<stamp hash>.jpg`
struct Name {
    prefix: String,
    full: String,
}

impl Name {
    fn new(image: &Path, target: Target) -> Result<Self, CacheError> {
        let source = |source| CacheError::Source { path: image.into(), source };
        let metadata = fs::metadata(image).map_err(source)?;
        let modified = metadata.modified().map_err(source)?;
        let stamp = hash(&(FORMAT_VERSION, metadata.len(), modified));
        let prefix = format!("{}-{target}-", path_hash(image));
        Ok(Self { full: format!("{prefix}{stamp}.jpg"), prefix })
    }
}

fn path_hash(image: &Path) -> String {
    hash(&image)
}

fn hash(value: &impl Hash) -> String {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// Never count, or delete, a file that Mindo did not create.
fn is_entry_name(name: &str) -> bool {
    let is_hash = |part: &str| part.len() == 16 && part.bytes().all(|b| b.is_ascii_hexdigit());
    let Some(stem) = name.strip_suffix(".jpg") else { return false };
    let parts: Vec<_> = stem.split('-').collect();
    matches!(parts[..], [path, _, stamp] if is_hash(path) && is_hash(stamp))
}

fn is_thumbnail(name: &str) -> bool {
    name.as_bytes().get(17) == Some(&b't')
}
