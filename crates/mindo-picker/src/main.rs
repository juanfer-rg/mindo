//! The wallpaper picker, a full screen carousel, and with `--settings` the
//! settings window. They only take memory while they are open, and everything
//! they do goes through the service.

mod bus;
mod carousel;
mod destination;
mod loader;
mod motion;
mod pixels;
mod search;
mod settings;
mod trace;
mod window;

use std::{cell::RefCell, path::Path, rc::Rc, thread};

use adw::prelude::*;
use gtk::{gio, glib};
use mindo::{PICKER_ID, Status};
use mindo_core::Library;

use bus::Place;
use destination::Destination;
use loader::Loader;
use search::Catalogue;

/// All that the thumbnails have.
const CARD_WIDTH: u32 = 512;

/// What has to be known before showing the window.
pub struct Startup {
    status: Result<Status, String>,
    place: Option<Place>,
    catalogue: Catalogue,
    /// The image shown where the user is.
    current: Option<usize>,
}

fn main() -> glib::ExitCode {
    trace::start();
    return_freed_images();
    if std::env::args().any(|argument| argument == "--settings") {
        return settings::run();
    }
    // GTK takes a while to start, so the images are loaded meanwhile.
    let (loader, loaded) = Loader::new(CARD_WIDTH);
    let (sender, startup) = async_channel::bounded(1);
    let first_cards = loader.clone();
    thread::spawn(move || {
        let _ = sender.try_send(prepare(&first_cards));
    });

    let app = adw::Application::builder().application_id(PICKER_ID).build();
    let resources = Rc::new(RefCell::new(Some((loader, loaded, startup))));
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
        } else if let Some((loader, loaded, startup)) = resources.take() {
            let hold = app.hold();
            let app = app.clone();
            glib::spawn_future_local(async move {
                if let Ok(startup) = startup.recv().await {
                    window::open(&app, startup, loader, loaded);
                }
                drop(hold);
            });
        }
    });
    app.run()
}

/// By default, glibc learns to keep large blocks for later, and after browsing
/// many images most of the memory would be unused.
fn return_freed_images() {
    // SAFETY: it only changes a parameter of the allocator, before any thread.
    unsafe { libc::mallopt(libc::M_MMAP_THRESHOLD, 128 * 1024) };
}

fn prepare(loader: &Loader) -> Startup {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE);
    let (status, place) = match &bus {
        Ok(bus) => (bus::status_now(bus), bus::place_now(bus)),
        Err(error) => (Err(error.message().to_owned()), None),
    };
    let folders: Vec<_> = status.iter().flat_map(|status| &status.folders).collect();
    let folders: Vec<_> = folders.into_iter().map(Into::into).collect();
    let catalogue = Catalogue::new(Library::scan(&folders).images().to_vec());

    let current = status.as_ref().ok().and_then(|status| {
        let (workspace, monitor) = place.clone().unzip();
        let destination = Destination::new(status, workspace, monitor.as_deref());
        let image = Path::new(destination.current(status)?);
        catalogue.images().binary_search_by(|candidate| candidate.as_path().cmp(image)).ok()
    });
    let around = motion::neighbours(current.unwrap_or(0), catalogue.images().len());
    loader.request_cards(around.into_iter().map(|i| catalogue.images()[i].clone()).collect());
    trace::event("prepared");
    Startup { status, place, catalogue, current }
}
