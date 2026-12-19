//! Small images for the lists. Only what is on the screen stays in memory.

use std::{
    cell::RefCell,
    collections::HashMap,
    path::{Path, PathBuf},
    rc::Rc,
};

use gtk::{gdk, glib, prelude::*};

use crate::loader::{Loaded, Loader};

/// Twice what the lists show, for screens with a scale.
const WIDTH: u32 = 400;

#[derive(Clone)]
pub struct Thumbnails {
    loader: Loader,
    shared: Rc<RefCell<Shared>>,
}

#[derive(Default)]
struct Shared {
    textures: HashMap<PathBuf, glib::WeakRef<gdk::Texture>>,
    /// In the order in which they were asked for.
    waiting: Vec<(PathBuf, glib::WeakRef<gtk::Picture>)>,
}

impl Thumbnails {
    pub fn new() -> Self {
        let (loader, loaded) = Loader::new(WIDTH);
        let this = Self { loader, shared: Rc::default() };
        let shared = Rc::downgrade(&this.shared);
        glib::spawn_future_local(async move {
            while let Ok(loaded) = loaded.recv().await {
                let Some(shared) = shared.upgrade() else { return };
                if let Loaded::Card { image, pixels } = loaded {
                    let texture = pixels.map(|pixels| pixels.card.into_texture());
                    shared.borrow_mut().receive(&image, texture.as_ref());
                }
            }
        });
        this
    }

    /// Shows the image in the widget, now or as soon as it is loaded.
    pub fn show(&self, picture: &gtk::Picture, image: &Path) {
        let mut shared = self.shared.borrow_mut();
        shared.waiting.retain(|(_, other)| other.upgrade().is_some_and(|p| p != *picture));
        let ready = shared.textures.get(image).and_then(glib::WeakRef::upgrade);
        picture.set_paintable(ready.as_ref());
        if ready.is_none() {
            shared.waiting.push((image.into(), picture.downgrade()));
            let mut images: Vec<PathBuf> = Vec::new();
            for (image, _) in &shared.waiting {
                if !images.contains(image) {
                    images.push(image.clone());
                }
            }
            self.loader.request_cards(images);
        }
    }

    /// The widget no longer needs its image.
    pub fn clear(&self, picture: &gtk::Picture) {
        picture.set_paintable(gdk::Paintable::NONE);
        let mut shared = self.shared.borrow_mut();
        shared.waiting.retain(|(_, other)| other.upgrade().is_some_and(|p| p != *picture));
    }
}

impl Shared {
    fn receive(&mut self, image: &Path, texture: Option<&gdk::Texture>) {
        self.textures.retain(|_, texture| texture.upgrade().is_some());
        self.waiting.retain(|(wanted, picture)| {
            if wanted != image {
                return true;
            }
            if let Some(picture) = picture.upgrade() {
                picture.set_paintable(texture);
            }
            false
        });
        if let Some(texture) = texture {
            self.textures.insert(image.into(), texture.downgrade());
        }
    }
}

/// An empty widget with the shape of the thumbnails.
pub fn picture(width: i32) -> gtk::Picture {
    gtk::Picture::builder()
        .width_request(width)
        .height_request(width * 9 / 16)
        .can_shrink(true)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .build()
}

/// Keeps the widget from growing to the size of its image.
pub fn framed(picture: &gtk::Picture, width: i32) -> adw::Clamp {
    adw::Clamp::builder().maximum_size(width).tightening_threshold(width).child(picture).build()
}
