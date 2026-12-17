//! Tells when something changes in the folders, without looking at them
//! periodically.

use std::{
    collections::HashMap,
    fs::File,
    io,
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    sync::mpsc::Sender,
    thread,
};

use inotify::{Inotify, WatchDescriptor, WatchMask, Watches};

use crate::service::Event;

pub struct Watcher {
    watches: Watches,
    known: HashMap<PathBuf, WatchDescriptor>,
}

impl Watcher {
    pub fn new(events: Sender<Event>) -> io::Result<Self> {
        let inotify = Inotify::init()?;
        let watches = inotify.watches();
        thread::Builder::new()
            .name("mindo-folders".into())
            .spawn(move || watch(inotify, &events))?;
        Ok(Self { watches, known: HashMap::new() })
    }

    /// Replaces the folders to watch. Returns whether any of them was not
    /// watched before: something may have changed in it since it was read.
    pub fn set_folders(&mut self, folders: &[PathBuf]) -> bool {
        let mut old = std::mem::take(&mut self.known);
        let mut any_new = false;
        for folder in folders {
            match self.add(folder) {
                Ok(watch) => {
                    // Adding it again returns the same watch, except when the
                    // folder has been replaced or its disk mounted again.
                    any_new |= old.remove(folder).as_ref() != Some(&watch);
                    self.known.insert(folder.clone(), watch);
                }
                Err(error) => eprintln!("cannot watch {}: {error}", folder.display()),
            }
        }
        for watch in old.into_values() {
            if !self.known.values().any(|known| *known == watch) {
                // It fails if the folder is already gone.
                let _ = self.watches.remove(watch);
            }
        }
        any_new
    }

    fn add(&mut self, folder: &Path) -> io::Result<WatchDescriptor> {
        let mask = WatchMask::CREATE
            | WatchMask::CLOSE_WRITE
            | WatchMask::MOVED_FROM
            | WatchMask::MOVED_TO
            | WatchMask::DELETE
            | WatchMask::DELETE_SELF
            | WatchMask::MOVE_SELF
            | WatchMask::ONLYDIR;
        self.watches.add(folder, mask)
    }
}

/// Waits for changes in the folders and for disks being mounted, which the
/// kernel reports through the list of mounts.
fn watch(mut inotify: Inotify, events: &Sender<Event>) {
    let mounts = File::open("/proc/self/mountinfo").ok();
    let mut buffer = [0; 4096];
    loop {
        let mut sources = [
            libc::pollfd { fd: inotify.as_raw_fd(), events: libc::POLLIN, revents: 0 },
            libc::pollfd {
                // Negative descriptors are ignored.
                fd: mounts.as_ref().map_or(-1, AsRawFd::as_raw_fd),
                events: libc::POLLPRI,
                revents: 0,
            },
        ];
        // SAFETY: the pointer and the length describe the array above.
        let ready = unsafe { libc::poll(sources.as_mut_ptr(), sources.len() as libc::nfds_t, -1) };
        if ready < 0 {
            if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                continue;
            }
            return;
        }
        if sources[1].revents != 0 && events.send(Event::DisksChanged).is_err() {
            return;
        }
        if sources[0].revents != 0 {
            match inotify.read_events(&mut buffer) {
                Ok(_) => {
                    if events.send(Event::FoldersChanged).is_err() {
                        return;
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => return,
            }
        }
    }
}
