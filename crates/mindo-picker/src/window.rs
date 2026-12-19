//! The window: the carousel and everything around it.

use std::{
    cell::{Cell, RefCell},
    path::Path,
    rc::{Rc, Weak},
    time::Duration,
};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use mindo::Status;

use crate::{
    Startup, bus,
    carousel::Carousel,
    destination::Destination,
    loader::{Loaded, Loader},
    search::Catalogue,
    trace,
};

const CSS: &str = include_str!("style.css");
/// While the service or the extension start.
const RETRY_SECONDS: u64 = 1;
const RETRIES: u32 = 8;
const MESSAGE_TIME: Duration = Duration::from_secs(4);
const PAGE: isize = 10;

struct Picker {
    window: adw::ApplicationWindow,
    message: gtk::Label,
    message_timer: RefCell<Option<glib::SourceId>>,
    carousel: Carousel,
    catalogue: Rc<Catalogue>,
    search: gtk::Entry,
    weekday: gtk::Label,
    date: gtk::Label,
    name: gtk::Label,
    detail: gtk::Label,
    slider: gtk::Scale,
    apply: gtk::Button,
    pause: gtk::Button,
    blur: gtk::ToggleButton,
    favorite: gtk::ToggleButton,
    destinations: gtk::Box,
    hints: gtk::Label,

    status: RefCell<Option<Status>>,
    destination: RefCell<Destination>,
    applying: Cell<bool>,
    clock_24h: bool,
}

pub fn open(
    app: &adw::Application,
    startup: Startup,
    loader: Loader,
    loaded: async_channel::Receiver<Loaded>,
) {
    adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    if let Some(display) = gdk::Display::default() {
        let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        gtk::style_context_add_provider_for_display(&display, &provider, priority);
    }

    let Startup { status, place, catalogue, current } = startup;
    let (status, error) = match status {
        Ok(status) => (Some(status), None),
        Err(error) => (None, Some(error)),
    };
    let blurred = status.as_ref().is_none_or(|status| status.picker_blur);
    let (workspace, connector) = place.unzip();
    let destination = status.as_ref().map_or_else(Destination::default, |status| {
        Destination::new(status, workspace, connector.as_deref())
    });

    let catalogue = Rc::new(catalogue);
    let picker = Picker::build(app, &catalogue, loader, blurred);
    picker.destination.replace(destination);
    picker.connect();
    // The first cards have been loading since the program started.
    while let Ok(card) = loaded.try_recv() {
        picker.carousel.receive(card);
    }
    picker.carousel.show_only((0..catalogue.images().len()).collect(), current.unwrap_or(0));
    picker.set_status(status);
    picker.run_clock();

    glib::spawn_future_local(glib::clone!(
        #[strong(rename_to = carousel)]
        picker.carousel,
        async move {
            while let Ok(loaded) = loaded.recv().await {
                carousel.receive(loaded);
            }
        }
    ));
    glib::spawn_future_local(follow(Rc::downgrade(&picker)));

    match connector.and_then(|connector| find_monitor(&connector)) {
        Some(monitor) => picker.window.fullscreen_on_monitor(&monitor),
        None => picker.window.fullscreen(),
    }
    picker.window.present();
    picker.search.grab_focus();
    trace::event("presented");
    if let Some(error) = error {
        picker.say(&error);
    }
    // The window keeps the rest alive.
    let window = picker.window.clone();
    let picker = Cell::new(Some(picker));
    window.connect_destroy(move |_| drop(picker.take()));
}

impl Picker {
    fn build(
        app: &adw::Application,
        catalogue: &Rc<Catalogue>,
        loader: Loader,
        blurred: bool,
    ) -> Rc<Self> {
        let label = |class: &str| gtk::Label::builder().css_classes([class]).build();
        let button = |icon: &str| {
            let button = gtk::Button::from_icon_name(icon);
            button.set_focusable(false);
            button.add_css_class("flat");
            button
        };
        let carousel = Carousel::new(Rc::clone(catalogue), loader, blurred);

        let (weekday, date) = (label("weekday"), label("date"));
        let search = gtk::Entry::builder()
            .placeholder_text("Search by file name")
            .primary_icon_name("system-search-symbolic")
            .width_request(360)
            .margin_top(14)
            .halign(gtk::Align::Center)
            .build();
        let top = gtk::Box::new(gtk::Orientation::Vertical, 2);
        top.set_halign(gtk::Align::Center);
        top.set_valign(gtk::Align::Start);
        top.set_margin_top(44);
        top.append(&weekday);
        top.append(&date);
        top.append(&search);

        let pause = button("media-playback-pause-symbolic");
        let blur = gtk::ToggleButton::builder()
            .label("Blur")
            .tooltip_text("Blur the preview (Ctrl+B)")
            .focusable(false)
            .active(blurred)
            .css_classes(["flat"])
            .build();
        let favorite = gtk::ToggleButton::builder()
            .icon_name(mindo::HEART_ICON)
            .tooltip_text("Favorite (Ctrl+D)")
            .focusable(false)
            .css_classes(["flat"])
            .build();
        let close = button("window-close-symbolic");
        close.set_tooltip_text(Some("Close (Esc)"));
        close.set_action_name(Some("window.close"));
        let corner = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        corner.add_css_class("glass");
        corner.set_halign(gtk::Align::End);
        corner.set_valign(gtk::Align::Start);
        corner.set_margin_top(28);
        corner.set_margin_end(28);
        corner.append(&favorite);
        corner.append(&blur);
        corner.append(&pause);
        corner.append(&close);

        let (name, detail) = (label("name"), label("detail"));
        name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        name.set_max_width_chars(60);
        let slider = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, 1.0, 1.0);
        slider.set_focusable(false);
        slider.set_width_request(420);
        slider.update_property(&[gtk::accessible::Property::Label("Position")]);

        let destinations = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let apply = gtk::Button::builder()
            .label("Apply")
            .focusable(false)
            .css_classes(["suggested-action", "pill"])
            .build();
        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        controls.set_halign(gtk::Align::Center);
        controls.set_margin_top(6);
        controls.append(&destinations);
        controls.append(&apply);

        let hints = label("hints");
        hints.set_margin_top(10);
        let bottom = gtk::Box::new(gtk::Orientation::Vertical, 6);
        bottom.set_halign(gtk::Align::Center);
        bottom.set_valign(gtk::Align::End);
        bottom.set_margin_bottom(28);
        // It always takes its place, so that nothing moves when it appears.
        let message = label("message");
        message.add_css_class("glass");
        message.set_halign(gtk::Align::Center);
        message.set_margin_bottom(14);
        message.set_opacity(0.0);
        bottom.append(&message);
        bottom.append(&name);
        bottom.append(&detail);
        bottom.append(&slider);
        bottom.append(&controls);
        bottom.append(&hints);

        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&carousel));
        for widget in [&top, &corner, &bottom] {
            overlay.add_overlay(widget);
        }
        let window = adw::ApplicationWindow::builder()
            .application(app)
            .title("Mindo")
            .default_width(1280)
            .default_height(720)
            .content(&overlay)
            .css_classes(["picker"])
            .build();

        let interface = gio::Settings::new("org.gnome.desktop.interface");
        Rc::new(Self {
            window,
            message,
            message_timer: RefCell::default(),
            carousel,
            catalogue: Rc::clone(catalogue),
            search,
            weekday,
            date,
            name,
            detail,
            slider,
            apply,
            pause,
            blur,
            favorite,
            destinations,
            hints,
            status: RefCell::default(),
            destination: RefCell::default(),
            applying: Cell::default(),
            clock_24h: interface.string("clock-format") == "24h",
        })
    }

    fn connect(self: &Rc<Self>) {
        let this = Rc::downgrade(self);
        let with = move |action: fn(&Rc<Self>)| {
            let this = Weak::clone(&this);
            move || {
                if let Some(this) = this.upgrade() {
                    action(&this);
                }
            }
        };
        self.carousel.connect_selected(with(Self::show_selected));
        self.carousel.connect_activated(with(Self::apply));
        let action = with(Self::apply);
        self.apply.connect_clicked(move |_| action());
        let action = with(Self::toggle_pause);
        self.pause.connect_clicked(move |_| action());
        let action = with(Self::save_blur);
        self.blur.connect_toggled(move |_| action());
        let action = with(Self::toggle_favorite);
        self.favorite.connect_clicked(move |_| action());
        let action = with(Self::filter);
        self.search.connect_changed(move |_| action());

        let this = Rc::downgrade(self);
        self.slider.connect_change_value(move |_, _, value| {
            if let Some(this) = this.upgrade() {
                this.carousel.select(value.round().max(0.0) as usize);
            }
            glib::Propagation::Proceed
        });

        // Before the search field, which is the one with the focus.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        let this = Rc::downgrade(self);
        keys.connect_key_pressed(move |_, key, _, modifiers| match this.upgrade() {
            Some(this) if this.press(key, modifiers) => glib::Propagation::Stop,
            _ => glib::Propagation::Proceed,
        });
        self.window.add_controller(keys);
    }

    fn press(self: &Rc<Self>, key: gdk::Key, modifiers: gdk::ModifierType) -> bool {
        if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            match key.to_lower() {
                gdk::Key::p => self.toggle_pause(),
                gdk::Key::d => self.toggle_favorite(),
                gdk::Key::b => self.blur.set_active(!self.blur.is_active()),
                _ => return false,
            }
            return true;
        }
        match key {
            gdk::Key::Left | gdk::Key::KP_Left => self.carousel.move_by(-1),
            gdk::Key::Right | gdk::Key::KP_Right => self.carousel.move_by(1),
            gdk::Key::Page_Up => self.carousel.move_by(-PAGE),
            gdk::Key::Page_Down => self.carousel.move_by(PAGE),
            gdk::Key::Home => self.carousel.select(0),
            gdk::Key::End => self.carousel.select(usize::MAX),
            gdk::Key::Up | gdk::Key::KP_Up => self.step(Destination::step_workspace, false),
            gdk::Key::Down | gdk::Key::KP_Down => self.step(Destination::step_workspace, true),
            gdk::Key::Tab => self.step(Destination::step_monitor, true),
            gdk::Key::ISO_Left_Tab => self.step(Destination::step_monitor, false),
            gdk::Key::Return | gdk::Key::KP_Enter => self.apply(),
            gdk::Key::Escape => self.window.close(),
            _ => return false,
        }
        true
    }

    // --- Images ---

    fn filter(self: &Rc<Self>) {
        let selected = self.carousel.selected_image();
        let found = self.catalogue.search(&self.search.text());
        // The same image stays selected while it is among the results.
        let position = selected.and_then(|image| found.binary_search(&image).ok());
        self.carousel.show_only(found, position.unwrap_or(0));
    }

    fn show_selected(self: &Rc<Self>) {
        let count = self.carousel.count();
        self.slider.set_range(0.0, count.saturating_sub(1).max(1) as f64);
        self.slider.set_value(self.carousel.selected() as f64);
        self.slider.set_sensitive(count > 1);
        self.update_caption();
    }

    fn update_caption(&self) {
        let image = self.carousel.selected_image().map(|i| self.catalogue.images()[i].as_path());
        self.apply.set_sensitive(image.is_some() && !self.applying.get());
        self.favorite.set_sensitive(image.is_some());
        self.favorite.set_active(image.is_some_and(|image| self.is_favorite(image)));
        let Some(image) = image else {
            let empty = self.catalogue.images().is_empty();
            self.name.set_label(if empty { "No images yet" } else { "No images match" });
            self.detail.set_label(if empty {
                "Add a folder in the settings of Mindo"
            } else {
                "Try other words from the file name"
            });
            return;
        };
        self.name.set_label(&image.file_name().unwrap_or_default().to_string_lossy());
        let mut detail = format!("{} of {}", self.carousel.selected() + 1, self.carousel.count());
        if let Some(status) = &*self.status.borrow() {
            let destination = self.destination.borrow();
            let shown = |wallpaper: &&mindo::Wallpaper| Path::new(&wallpaper.image) == image;
            if status.wallpapers.iter().filter(shown).any(|w| destination.includes(w)) {
                detail += &format!("  ·  now on {}", destination.describe(status.mode));
            }
        }
        self.detail.set_label(&detail);
    }

    fn apply(self: &Rc<Self>) {
        let Some(image) = self.carousel.selected_image() else { return };
        let image = self.catalogue.images()[image].to_string_lossy().into_owned();
        if self.applying.replace(true) {
            return;
        }
        self.update_caption();
        let (workspace, monitor) = self.destination.borrow().arguments();
        let place =
            self.status.borrow().as_ref().map(|s| self.destination.borrow().describe(s.mode));
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            let arguments = (image, workspace, monitor).to_variant();
            let result = bus::call("SetWallpaper", Some(arguments)).await;
            this.applying.set(false);
            match result {
                Ok(()) => this.say(&format!("Applied to {}", place.unwrap_or_default())),
                Err(error) => this.say(&error),
            }
            trace::event("applied");
            this.refresh().await;
        });
    }

    // --- State of the service ---

    fn set_status(self: &Rc<Self>, status: Option<Status>) {
        if let Some(status) = &status {
            let destination = self.destination.borrow().updated(status);
            self.destination.replace(destination);
            let (icon, text) = if status.paused {
                ("media-playback-start-symbolic", "Resume the automatic changes (Ctrl+P)")
            } else {
                ("media-playback-pause-symbolic", "Pause the automatic changes (Ctrl+P)")
            };
            self.pause.set_icon_name(icon);
            self.pause.set_tooltip_text(Some(text));
        }
        self.pause.set_sensitive(status.is_some());
        self.status.replace(status);
        self.show_destinations();
        self.update_caption();
    }

    async fn refresh(self: &Rc<Self>) {
        match bus::status().await {
            Ok(status) => self.set_status(Some(status)),
            Err(error) => self.say(&error),
        }
    }

    fn toggle_pause(self: &Rc<Self>) {
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            match bus::call("Toggle", None).await {
                Ok(()) => {
                    this.refresh().await;
                    let paused = this.status.borrow().as_ref().is_some_and(|s| s.paused);
                    let state = if paused { "paused" } else { "resumed" };
                    this.say(&format!("Automatic changes {state}"));
                }
                Err(error) => this.say(&error),
            }
        });
    }

    fn is_favorite(&self, image: &Path) -> bool {
        let status = self.status.borrow();
        status.iter().flat_map(|status| &status.favorites).any(|known| Path::new(known) == image)
    }

    fn toggle_favorite(self: &Rc<Self>) {
        let Some(image) = self.carousel.selected_image() else { return };
        let image = &self.catalogue.images()[image];
        let favorite = !self.is_favorite(image);
        let arguments = (image.to_string_lossy().as_ref(), favorite).to_variant();
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            match bus::call("SetFavorite", Some(arguments)).await {
                Ok(()) if favorite => this.say("Added to the favorites"),
                Ok(()) => this.say("Removed from the favorites"),
                Err(error) => this.say(&error),
            }
            this.refresh().await;
        });
    }

    fn save_blur(self: &Rc<Self>) {
        let blur = self.blur.is_active();
        self.carousel.set_blur(blur);
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            if let Err(error) = bus::call("SetPickerBlur", Some((blur,).to_variant())).await {
                this.say(&error);
            }
        });
    }

    fn say(self: &Rc<Self>, text: &str) {
        self.message.set_label(text);
        self.message.set_opacity(1.0);
        self.message.announce(text, gtk::AccessibleAnnouncementPriority::Medium);
        let this = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(MESSAGE_TIME, move || {
            if let Some(this) = this.upgrade() {
                this.message_timer.take();
                this.message.set_opacity(0.0);
            }
        });
        if let Some(previous) = self.message_timer.replace(Some(timer)) {
            previous.remove();
        }
    }

    // --- Destination ---

    fn step(self: &Rc<Self>, step: fn(&mut Destination, bool), forward: bool) {
        step(&mut self.destination.borrow_mut(), forward);
        self.show_destinations();
        self.update_caption();
    }

    fn show_destinations(self: &Rc<Self>) {
        while let Some(child) = self.destinations.first_child() {
            self.destinations.remove(&child);
        }
        let destination = self.destination.borrow().clone();
        let mut hints = vec!["←  → browse"];
        if destination.workspaces.len() > 1 {
            hints.push("↑  ↓ workspace");
        }
        if destination.monitors.len() > 1 {
            hints.push("Tab monitor");
        }
        hints.extend([
            "Enter apply",
            "Ctrl+P pause",
            "Ctrl+B blur",
            "Ctrl+D favorite",
            "Esc close",
        ]);
        self.hints.set_label(&hints.join("      "));
        let options = destination.workspaces.iter().map(|w| (w.to_string(), Some(*w)));
        self.add_group("Workspace", options, &destination.workspace, |d, w| d.workspace = w);
        let options = destination.monitors.iter().map(|m| (m.clone(), Some(m.clone())));
        self.add_group("Monitor", options, &destination.monitor, |d, m| d.monitor = m);
    }

    fn add_group<T: Clone + PartialEq + 'static>(
        self: &Rc<Self>,
        title: &str,
        options: impl ExactSizeIterator<Item = (String, Option<T>)>,
        chosen: &Option<T>,
        choose: fn(&mut Destination, Option<T>),
    ) {
        if options.len() == 0 {
            return;
        }
        let group = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        group.add_css_class("glass");
        group.append(&gtk::Label::builder().label(title).css_classes(["title"]).build());
        let all = (options.len() > 1).then(|| ("All".to_owned(), None));
        for (label, value) in options.chain(all) {
            let button = gtk::ToggleButton::builder()
                .label(label)
                .active(value == *chosen)
                .focusable(false)
                .css_classes(["flat"])
                .build();
            let this = Rc::downgrade(self);
            button.connect_clicked(move |_| {
                if let Some(this) = this.upgrade() {
                    choose(&mut this.destination.borrow_mut(), value.clone());
                    this.show_destinations();
                    this.update_caption();
                }
            });
            group.append(&button);
        }
        self.destinations.append(&group);
    }

    // --- Clock ---

    fn run_clock(self: &Rc<Self>) {
        let Ok(now) = glib::DateTime::now_local() else { return };
        let text = |format: &str| now.format(format).map(String::from).unwrap_or_default();
        self.weekday.set_label(&text("%A"));
        let time = if self.clock_24h { "%H:%M" } else { "%-I:%M %p" };
        self.date.set_label(&text(&format!("%-d %B %Y  ·  {time}")));

        let left = Duration::from_secs_f64(60.0 - now.seconds() + 0.01);
        let this = Rc::downgrade(self);
        glib::timeout_add_local_once(left, move || {
            if let Some(this) = this.upgrade() {
                this.run_clock();
            }
        });
    }
}

/// Keeps the state up to date: it waits for the service to start, and then for
/// each automatic change.
async fn follow(picker: Weak<Picker>) {
    let mut retries = 0;
    loop {
        let Some(this) = picker.upgrade() else { return };
        let (missing, next) = match &*this.status.borrow() {
            Some(status) => (status.wallpapers.is_empty(), status.next_change_seconds),
            None => (true, None),
        };
        drop(this);
        let seconds = match next {
            _ if missing && retries < RETRIES => RETRY_SECONDS,
            Some(seconds) => seconds + 1,
            // Nothing changes by itself; this only notices a pause that ends.
            None => 30,
        };
        retries += u32::from(missing);
        glib::timeout_future(Duration::from_secs(seconds)).await;
        let Some(this) = picker.upgrade() else { return };
        if let Ok(status) = bus::status().await {
            this.set_status(Some(status));
        }
    }
}

fn find_monitor(connector: &str) -> Option<gdk::Monitor> {
    let monitors = gdk::Display::default()?.monitors();
    monitors
        .iter::<gdk::Monitor>()
        .flatten()
        .find(|monitor| monitor.connector().as_deref() == Some(connector))
}
