use std::{
    collections::VecDeque,
    panic::{AssertUnwindSafe, catch_unwind},
    path::PathBuf,
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread::{self, JoinHandle},
};

use super::{Cache, CacheError, Target};

/// One image and everything it is needed for, so that it is decoded once.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Job {
    pub image: PathBuf,
    pub targets: Vec<Target>,
}

/// The files are in the same order as the targets of the job, which may have
/// lost its wallpapers if the cache was full.
#[derive(Debug)]
pub struct Report {
    pub job: Job,
    pub result: Result<Vec<PathBuf>, CacheError>,
}

/// Prepares images away from the caller's thread.
///
/// One thread at normal priority serves what is needed now. The others, at the
/// lowest priority, fill the cache: their number is the limit of CPU cores used
/// in the background. Idle threads sleep. Dropping the worker waits for the
/// images being prepared and discards the rest.
pub struct Worker {
    shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

struct Shared {
    cache: Arc<Cache>,
    queue: Mutex<Queue>,
    changed: Condvar,
    on_done: Box<dyn Fn(Report) + Send + Sync>,
}

#[derive(Default)]
struct Queue {
    urgent: VecDeque<Job>,
    background: VecDeque<Job>,
    running: usize,
    stop: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Urgent,
    Background,
}

impl Worker {
    /// `on_done` is called from the worker threads, once per finished job.
    pub fn new(
        cache: Arc<Cache>,
        background_threads: usize,
        on_done: impl Fn(Report) + Send + Sync + 'static,
    ) -> std::io::Result<Self> {
        release_large_buffers();
        let shared = Arc::new(Shared {
            cache,
            queue: Mutex::default(),
            changed: Condvar::new(),
            on_done: Box::new(on_done),
        });
        let mut worker = Self { shared, threads: Vec::new() };
        for index in 0..=background_threads {
            let role = if index == 0 { Role::Urgent } else { Role::Background };
            let shared = Arc::clone(&worker.shared);
            let thread = thread::Builder::new()
                .name("mindo-cache".into())
                .spawn(move || shared.run(role))?;
            worker.threads.push(thread);
        }
        Ok(worker)
    }

    /// Asks for images that are needed soon. Repeated requests are ignored.
    pub fn request(&self, jobs: impl IntoIterator<Item = Job>) {
        let mut queue = self.shared.lock();
        for job in jobs {
            if !queue.urgent.contains(&job) {
                queue.urgent.push_back(job);
            }
        }
        self.shared.changed.notify_all();
    }

    /// Replaces the list of images to prepare when there is nothing better to
    /// do. Wallpapers are left out once the cache is full.
    pub fn fill(&self, jobs: impl IntoIterator<Item = Job>) {
        self.shared.lock().background = jobs.into_iter().collect();
        self.shared.changed.notify_all();
    }

    /// Jobs waiting or being prepared.
    pub fn pending(&self) -> usize {
        let queue = self.shared.lock();
        queue.urgent.len() + queue.background.len() + queue.running
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.shared.lock().stop = true;
        self.shared.changed.notify_all();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn run(&self, role: Role) {
        if role == Role::Background {
            // SAFETY: plain system call. On Linux, 0 means the calling thread.
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 19) };
        }
        while let Some(mut job) = self.wait(role) {
            if role == Role::Background && !self.cache.has_room() {
                job.targets.retain(|target| matches!(target, Target::Thumbnail { .. }));
            }
            // A decoder that panics with a strange file must not end the thread.
            let prepare = AssertUnwindSafe(|| self.cache.prepare(&job.image, &job.targets));
            let result = catch_unwind(prepare).unwrap_or_else(|_| {
                let message = "the decoder failed".into();
                Err(CacheError::Damaged { path: job.image.clone(), message })
            });
            (self.on_done)(Report { job, result });
            self.finish();
        }
    }

    fn wait(&self, role: Role) -> Option<Job> {
        let mut queue = self.lock();
        loop {
            if queue.stop {
                return None;
            }
            let job = match role {
                Role::Urgent => queue.urgent.pop_front(),
                Role::Background => queue.background.pop_front(),
            };
            if job.is_some() {
                queue.running += 1;
                return job;
            }
            queue = self.changed.wait(queue).unwrap_or_else(PoisonError::into_inner);
        }
    }

    fn finish(&self) {
        let mut queue = self.lock();
        queue.running -= 1;
        let idle = queue.running == 0 && queue.urgent.is_empty() && queue.background.is_empty();
        drop(queue);
        if idle {
            release_free_memory();
        }
    }
}

// Decoding takes a lot of memory for a moment. By default glibc learns from it
// and keeps tens of megabytes per thread for as long as the process lives.

/// Makes glibc always return large buffers to the system. It affects the whole
/// process, where nothing else needs buffers of this size.
fn release_large_buffers() {
    // SAFETY: plain settings call, without preconditions.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::mallopt(libc::M_MMAP_THRESHOLD, 512 << 10)
    };
}

fn release_free_memory() {
    // SAFETY: it has no preconditions.
    #[cfg(target_env = "gnu")]
    unsafe {
        libc::malloc_trim(0)
    };
}
