use std::{
    collections::{BTreeMap, HashSet},
    env, fs, io,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use crate::source::Source;

const EXTENSIONS: [&str; 3] = ["jpg", "jpeg", "png"];

/// The images found in the user's folders, sorted by path.
#[derive(Clone, Debug, Default)]
pub struct Library {
    images: Vec<PathBuf>,
    folders: Vec<PathBuf>,
    problems: Vec<ScanProblem>,
    /// What the slots with a source of their own can show, also sorted.
    pools: BTreeMap<Source, Vec<PathBuf>>,
}

/// A folder or file that had to be skipped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScanProblem {
    pub path: PathBuf,
    pub message: String,
}

impl Library {
    /// Looks for images in the folders and everything below them, except
    /// hidden files and folders. Files are not opened: damaged ones are found
    /// out when the cache prepares them, and then dropped with `remove`.
    pub fn scan(folders: &[PathBuf]) -> Self {
        let mut library = Self::default();
        let mut visited = HashSet::new();
        for folder in folders {
            library.scan_folder(&expand_home(folder), &mut visited);
        }
        library.images.sort_unstable();
        library.images.dedup();
        library
    }

    /// Also reads what the given sources offer, without adding it to the
    /// general images.
    pub fn scan_with<'a>(
        folders: &[PathBuf],
        sources: impl IntoIterator<Item = &'a Source>,
        favorites: &[PathBuf],
    ) -> Self {
        let mut library = Self::scan(folders);
        for source in sources {
            if library.pools.contains_key(source) {
                continue;
            }
            let single = |image: &PathBuf| Some(expand_home(image)).filter(|image| image.is_file());
            let mut pool: Vec<_> = match source {
                Source::Image(image) => single(image).into_iter().collect(),
                Source::Favorites => favorites.iter().filter_map(single).collect(),
                Source::Folder(folder) => {
                    let found = Self::scan(std::slice::from_ref(folder));
                    for folder in found.folders {
                        if !library.folders.contains(&folder) {
                            library.folders.push(folder);
                        }
                    }
                    for problem in found.problems {
                        if !library.problems.contains(&problem) {
                            library.problems.push(problem);
                        }
                    }
                    found.images
                }
            };
            pool.sort_unstable();
            pool.dedup();
            library.pools.insert(source.clone(), pool);
        }
        library
    }

    /// Whether both offer the same images.
    pub fn has_same_images(&self, other: &Self) -> bool {
        self.images == other.images && self.pools == other.pools
    }

    /// What a slot with that source can show: the general images while the
    /// source has nothing.
    pub fn pool(&self, source: Option<&Source>) -> &[PathBuf] {
        let own = source.and_then(|source| self.pools.get(source));
        own.filter(|pool| !pool.is_empty()).unwrap_or(&self.images)
    }

    /// The general images and the ones of every source. Some may repeat.
    pub fn every_image(&self) -> impl Iterator<Item = &PathBuf> {
        self.images.iter().chain(self.pools.values().flatten())
    }

    /// From the general folders.
    pub fn images(&self) -> &[PathBuf] {
        &self.images
    }

    /// Every folder that was read, including the ones inside others.
    pub fn folders(&self) -> &[PathBuf] {
        &self.folders
    }

    pub fn problems(&self) -> &[ScanProblem] {
        &self.problems
    }

    pub fn is_empty(&self) -> bool {
        self.every_image().next().is_none()
    }

    pub fn contains(&self, image: &Path) -> bool {
        is_in(&self.images, image) || self.pools.values().any(|pool| is_in(pool, image))
    }

    pub fn remove(&mut self, image: &Path) {
        for images in std::iter::once(&mut self.images).chain(self.pools.values_mut()) {
            if let Ok(index) = position(images, image) {
                images.remove(index);
            }
        }
    }

    fn scan_folder(&mut self, folder: &Path, visited: &mut HashSet<(u64, u64)>) {
        if let Err(error) = self.try_scan_folder(folder, visited) {
            self.report(folder, error.to_string());
        }
    }

    fn try_scan_folder(
        &mut self,
        folder: &Path,
        visited: &mut HashSet<(u64, u64)>,
    ) -> io::Result<()> {
        // Folders may overlap, or form loops through symbolic links.
        let metadata = fs::metadata(folder)?;
        if !visited.insert((metadata.dev(), metadata.ino())) {
            return Ok(());
        }
        let entries = fs::read_dir(folder)?;
        self.folders.push(folder.into());
        for entry in entries {
            let entry = entry?;
            let path = entry.path();
            if entry.file_name().as_encoded_bytes().starts_with(b".") {
                continue;
            }
            let mut kind = entry.file_type()?;
            if kind.is_symlink() {
                let Ok(metadata) = fs::metadata(&path) else { continue };
                kind = metadata.file_type();
            }
            if kind.is_dir() {
                self.scan_folder(&path, visited);
            } else if kind.is_file() && has_image_extension(&path) {
                // Neither the state file nor D-Bus can carry other names.
                if path.to_str().is_some() {
                    self.images.push(path);
                } else {
                    self.report(&path, "the name is not valid UTF-8".into());
                }
            }
        }
        Ok(())
    }

    fn report(&mut self, path: &Path, message: String) {
        self.problems.push(ScanProblem { path: path.into(), message });
    }
}

fn position(images: &[PathBuf], image: &Path) -> Result<usize, usize> {
    images.binary_search_by(|candidate| candidate.as_path().cmp(image))
}

pub(crate) fn is_in(images: &[PathBuf], image: &Path) -> bool {
    position(images, image).is_ok()
}

pub fn has_image_extension(path: &Path) -> bool {
    path.extension().is_some_and(|found| EXTENSIONS.iter().any(|e| found.eq_ignore_ascii_case(e)))
}

/// Replaces a leading `~` with the home folder.
pub fn expand_home(path: &Path) -> PathBuf {
    match (path.strip_prefix("~"), env::home_dir()) {
        (Ok(rest), Some(home)) => home.join(rest),
        _ => path.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt, os::unix::fs::symlink};

    use super::*;

    #[test]
    fn finds_images_and_skips_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("sub/.hidden")).unwrap();
        for name in
            ["b.jpg", "a.PNG", "sub/c.jpeg", "notes.txt", "jpg", ".d.jpg", "sub/.hidden/e.jpg"]
        {
            fs::write(root.join(name), "").unwrap();
        }
        fs::create_dir(root.join("folder.jpg")).unwrap();
        symlink(root, root.join("sub/loop")).unwrap();
        symlink(root.join("gone"), root.join("broken.jpg")).unwrap();

        // Overlapping folders do not repeat images.
        let library = Library::scan(&[root.into(), root.join("sub")]);
        let expected = ["a.PNG", "b.jpg", "sub/c.jpeg"].map(|name| root.join(name));
        assert_eq!(library.images(), expected);
        assert!(library.problems().is_empty());
        let mut folders = library.folders().to_vec();
        folders.sort_unstable();
        assert_eq!(folders, [root.into(), root.join("folder.jpg"), root.join("sub")]);
    }

    #[test]
    fn missing_folders_are_reported_without_losing_the_others() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("a.jpg"), "").unwrap();
        let missing = dir.path().join("missing");
        let library = Library::scan(&[missing.clone(), dir.path().into()]);
        assert_eq!(library.images().len(), 1);
        assert_eq!(library.problems().len(), 1);
        assert_eq!(library.problems()[0].path, missing);
    }

    #[test]
    fn names_that_are_not_utf8_are_reported() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(OsStr::from_bytes(b"\xff.jpg")), "").unwrap();
        let library = Library::scan(&[dir.path().into()]);
        assert!(library.is_empty());
        assert_eq!(library.problems().len(), 1);
    }

    #[test]
    fn remove_drops_one_image() {
        let dir = tempfile::tempdir().unwrap();
        for name in ["a.jpg", "b.jpg"] {
            fs::write(dir.path().join(name), "").unwrap();
        }
        let mut library = Library::scan(&[dir.path().into()]);
        library.remove(&dir.path().join("a.jpg"));
        library.remove(&dir.path().join("never.jpg"));
        assert!(!library.contains(&dir.path().join("a.jpg")));
        assert!(library.contains(&dir.path().join("b.jpg")));
    }
}
