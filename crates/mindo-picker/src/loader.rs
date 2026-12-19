//! Loads the images in other threads, the most urgent first.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    thread,
};

use image::{ImageFormat, RgbImage};
use mindo_core::{
    Target,
    cache::{find_prepared, render_once},
    files,
};

use crate::pixels::{self, Pixels};

/// The thumbnails that the service prepares.
const THUMBNAIL: Target = Target::Thumbnail { size: 512 };
const THREADS: usize = 3;

pub enum Loaded {
    Card {
        image: PathBuf,
        /// `None` if the image cannot be read.
        pixels: Option<CardPixels>,
    },
    Detail {
        image: PathBuf,
        pixels: Option<DetailPixels>,
    },
}

pub struct CardPixels {
    pub card: Pixels,
    pub blurred: Pixels,
}

/// For the image in the centre, once the carousel stops.
pub struct DetailPixels {
    pub card: Pixels,
    /// The image as it will look on the monitor.
    pub full: Pixels,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetailRequest {
    pub image: PathBuf,
    pub card_width: u32,
    /// In pixels.
    pub monitor: (u32, u32),
}

#[derive(Default)]
struct Queue {
    /// The most urgent first.
    cards: Vec<PathBuf>,
    detail: Option<DetailRequest>,
    loading: HashSet<PathBuf>,
}

#[derive(Clone)]
pub struct Loader {
    shared: Arc<(Mutex<Queue>, Condvar)>,
}

impl Loader {
    /// The cards are never wider than that, in pixels.
    pub fn new(card_width: u32) -> (Self, async_channel::Receiver<Loaded>) {
        let (sender, receiver) = async_channel::unbounded();
        let loader = Self { shared: Arc::default() };
        for _ in 0..THREADS {
            let (loader, sender) = (loader.clone(), sender.clone());
            thread::spawn(move || loader.work(card_width, &sender));
        }
        (loader, receiver)
    }

    /// Replaces the cards that were still waiting. The ones already loaded
    /// must not be in the list.
    pub fn request_cards(&self, images: Vec<PathBuf>) {
        self.queue().cards = images;
        self.shared.1.notify_all();
    }

    /// Replaces the previous one, if it was still waiting.
    pub fn request_detail(&self, request: Option<DetailRequest>) {
        self.queue().detail = request;
        self.shared.1.notify_all();
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.shared.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn work(&self, card_width: u32, results: &async_channel::Sender<Loaded>) {
        let cache = files::cache_dir().unwrap_or_default();
        let mut queue = self.queue();
        loop {
            let result = if let Some(image) = queue.next_card() {
                queue.loading.insert(image.clone());
                drop(queue);
                let pixels = load_card(&cache, &image, card_width);
                queue = self.queue();
                queue.loading.remove(&image);
                Loaded::Card { image, pixels }
            } else if let Some(request) = queue.detail.take() {
                drop(queue);
                let pixels = load_detail(&cache, &request);
                queue = self.queue();
                Loaded::Detail { image: request.image, pixels }
            } else {
                queue = self.shared.1.wait(queue).unwrap_or_else(PoisonError::into_inner);
                continue;
            };
            if results.try_send(result).is_err() {
                return;
            }
        }
    }
}

impl Queue {
    fn next_card(&mut self) -> Option<PathBuf> {
        while !self.cards.is_empty() {
            let image = self.cards.remove(0);
            // It may have been asked for again while it was being loaded.
            if !self.loading.contains(&image) {
                return Some(image);
            }
        }
        None
    }
}

fn load_card(cache: &Path, image: &Path, width: u32) -> Option<CardPixels> {
    let thumbnail = load(cache, image, THUMBNAIL)?;
    let card = pixels::card(&thumbnail, width)?;
    Some(CardPixels { card, blurred: pixels::blurred(&thumbnail)? })
}

fn load_detail(cache: &Path, request: &DetailRequest) -> Option<DetailPixels> {
    let (width, height) = request.monitor;
    let full = load(cache, &request.image, Target::Wallpaper { width, height })?;
    let card = pixels::card(&full, request.card_width)?;
    Some(DetailPixels { card, full: pixels::opaque(&full) })
}

/// What the service has not prepared is prepared here, without storing it: the
/// service is the only one that knows what can be removed to make room.
fn load(cache: &Path, image: &Path, target: Target) -> Option<RgbImage> {
    let prepared = find_prepared(cache, image, target).ok()?;
    let jpeg = match prepared.and_then(|file| fs::read(file).ok()) {
        Some(jpeg) => jpeg,
        None => render_once(image, target).ok()?,
    };
    let image = image::load_from_memory_with_format(&jpeg, ImageFormat::Jpeg).ok()?;
    Some(image.into_rgb8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unprepared_images_are_loaded_and_damaged_ones_reported() {
        let dir = tempfile::tempdir().unwrap();
        let (good, bad) = (dir.path().join("good.jpg"), dir.path().join("bad.jpg"));
        RgbImage::new(800, 450).save(&good).unwrap();
        fs::write(&bad, "nothing").unwrap();

        let (loader, results) = Loader::new(512);
        loader.request_cards(vec![good.clone(), bad.clone()]);
        let mut found = Vec::new();
        for _ in 0..2 {
            if let Ok(Loaded::Card { image, pixels }) = results.recv_blocking() {
                found.push((image, pixels.map(|pixels| pixels.card.width)));
            }
        }
        found.sort();
        assert_eq!(found, [(bad, None), (good.clone(), Some(512))]);

        loader.request_detail(Some(DetailRequest {
            image: good,
            card_width: 400,
            monitor: (640, 480),
        }));
        let Ok(Loaded::Detail { pixels: Some(pixels), .. }) = results.recv_blocking() else {
            panic!("no detail");
        };
        assert_eq!(pixels.card.width, 400);
        assert_eq!((pixels.full.width, pixels.full.height), (600, 450));
    }
}
