//! The settings window. It lives in the same program as the picker, to share
//! the code and the libraries, but runs as another application: each one ends
//! when its window closes, and the desktop tells them apart.

mod autostart;
mod folders;
mod general;
mod history;
mod illustration;
mod picker_page;
mod places;
mod shortcut;
mod thumbnails;

use std::{
    cell::{Cell, RefCell},
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use mindo::{BUS_NAME, CONTROL_INTERFACE, Display, OBJECT_PATH, SETTINGS_ID, Status};

use crate::{bus, trace};
use thumbnails::Thumbnails;

const CSS: &str = include_str!("style.css");

/// Shows the state of the service in one section.
trait Page {
    fn widget(&self) -> gtk::Widget;
    fn update(&self, status: &Status);
}

/// What every section needs.
struct Context {
    window: adw::ApplicationWindow,
    toasts: adw::ToastOverlay,
    banner: adw::Banner,
    thumbnails: Thumbnails,
    status: RefCell<Option<Status>>,
    /// When the status was received, to count the time down.
    received: Cell<Instant>,
    /// While the widgets are being set from the status, and not by the user.
    updating: Cell<bool>,
    /// A newer answer makes the older ones useless.
    asked: Cell<u32>,
    pages: RefCell<Vec<Rc<dyn Page>>>,
}

pub fn run() -> glib::ExitCode {
    let app = adw::Application::builder().application_id(SETTINGS_ID).build();
    app.connect_activate(|app| match app.active_window() {
        Some(window) => window.present(),
        None => open(app),
    });
    // In the launcher, with the right button. It does not open the settings.
    let picker = gio::ActionEntry::builder("picker").activate(|app: &adw::Application, _, _| {
        let hold = app.hold();
        glib::spawn_future_local(async move {
            if let Err(error) = bus::open_picker().await {
                eprintln!("cannot open the picker: {error}");
            }
            drop(hold);
        });
    });
    app.add_action_entries([picker.build()]);
    // The option is not for GTK.
    app.run_with_args(&std::env::args().filter(|a| a != "--settings").collect::<Vec<_>>())
}

fn open(app: &adw::Application) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(CSS);
    if let Some(display) = gdk::Display::default() {
        let priority = gtk::STYLE_PROVIDER_PRIORITY_APPLICATION;
        gtk::style_context_add_provider_for_display(&display, &provider, priority);
    }

    let window = adw::ApplicationWindow::builder()
        .application(app)
        .title("Mindo")
        .default_width(1000)
        .default_height(760)
        .width_request(360)
        .height_request(320)
        .build();
    let context = Rc::new(Context {
        window: window.clone(),
        toasts: adw::ToastOverlay::new(),
        banner: adw::Banner::new(""),
        thumbnails: Thumbnails::new(),
        status: RefCell::default(),
        received: Cell::new(Instant::now()),
        updating: Cell::default(),
        asked: Cell::default(),
        pages: RefCell::default(),
    });
    let sections: [(&str, &str, Rc<dyn Page>); 5] = [
        ("General", "preferences-system-symbolic", general::General::new(&context)),
        ("Places", "video-display-symbolic", places::Places::new(&context)),
        ("Folders", "folder-symbolic", folders::Folders::new(&context)),
        ("History", "document-open-recent-symbolic", history::History::new(&context)),
        ("Picker", "input-keyboard-symbolic", picker_page::PickerPage::new(&context)),
    ];
    build(&context, &sections);
    context.pages.replace(sections.into_iter().map(|(_, _, page)| page).collect());
    context.refresh();

    let weak = Rc::downgrade(&context);
    glib::spawn_future_local(async move {
        let Ok(bus) = gio::bus_get_future(gio::BusType::Session).await else { return };
        let notice = weak.clone();
        let subscription = bus.subscribe_to_signal(
            Some(BUS_NAME),
            Some(CONTROL_INTERFACE),
            Some("Changed"),
            Some(OBJECT_PATH),
            None,
            gio::DBusSignalFlags::NONE,
            move |_| {
                if let Some(context) = notice.upgrade() {
                    context.refresh();
                }
            },
        );
        // Until the window is closed, which also ends the program.
        if let Some(context) = weak.upgrade() {
            let subscription = Cell::new(Some(subscription));
            context.window.connect_destroy(move |_| drop(subscription.take()));
        }
    });

    // The pages keep weak references, and the window keeps this one.
    let keep = Cell::new(Some(context));
    window.connect_destroy(move |_| drop(keep.take()));
    window.present();
    trace::event("presented");
}

fn build(context: &Rc<Context>, sections: &[(&str, &str, Rc<dyn Page>)]) {
    let list = gtk::ListBox::builder().css_classes(["navigation-sidebar"]).build();
    let stack = gtk::Stack::builder()
        .transition_type(gtk::StackTransitionType::Crossfade)
        .vexpand(true)
        .build();
    for (title, icon, page) in sections {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        row.set_margin_top(8);
        row.set_margin_bottom(8);
        row.append(&gtk::Image::from_icon_name(icon));
        row.append(&gtk::Label::new(Some(title)));
        list.append(&row);
        stack.add_named(&page.widget(), Some(title));
    }

    let icon = gtk::Image::builder().icon_name(mindo::ICON).pixel_size(28).build();
    let title = gtk::Box::new(gtk::Orientation::Horizontal, 12);
    title.append(&icon);
    title.append(&gtk::Label::builder().label("Mindo").css_classes(["heading"]).build());
    let header = adw::HeaderBar::builder().show_title(false).build();
    title.set_margin_start(8);
    header.pack_start(&title);
    let sidebar = adw::ToolbarView::builder().content(&list).build();
    sidebar.add_top_bar(&header);

    let content = adw::ToolbarView::builder().content(&stack).build();
    // Each section has its title inside.
    content.add_top_bar(&adw::HeaderBar::builder().show_title(false).build());
    content.add_top_bar(&context.banner);
    let content = adw::NavigationPage::builder().title("General").child(&content).build();

    let split = adw::NavigationSplitView::builder()
        .sidebar(&adw::NavigationPage::builder().title("Mindo").child(&sidebar).build())
        .content(&content)
        .min_sidebar_width(200.0)
        .max_sidebar_width(220.0)
        .build();
    let narrow = adw::BreakpointCondition::new_length(
        adw::BreakpointConditionLengthType::MaxWidth,
        640.0,
        adw::LengthUnit::Sp,
    );
    let breakpoint = adw::Breakpoint::new(narrow);
    breakpoint.add_setter(&split, "collapsed", Some(&true.to_value()));
    context.window.add_breakpoint(breakpoint);

    let titles: Vec<_> = sections.iter().map(|(title, ..)| title.to_string()).collect();
    let show = glib::clone!(
        #[weak]
        split,
        move |row: &gtk::ListBoxRow| {
            let title = &titles[row.index() as usize];
            stack.set_visible_child_name(title);
            content.set_title(title);
            split.set_show_content(true);
        }
    );
    list.connect_row_activated(move |_, row| show(row));
    list.select_row(list.row_at_index(0).as_ref());
    split.set_show_content(true);

    let weak = Rc::downgrade(context);
    context.banner.connect_button_clicked(move |_| {
        if let Some(context) = weak.upgrade() {
            context.enable_extension();
        }
    });
    context.toasts.set_child(Some(&split));
    context.window.set_content(Some(&context.toasts));
}

impl Context {
    fn refresh(self: &Rc<Self>) {
        let this = Rc::clone(self);
        let turn = self.asked.get().wrapping_add(1);
        self.asked.set(turn);
        glib::spawn_future_local(async move {
            let status = bus::status().await;
            if this.asked.get() != turn {
                return;
            }
            match status {
                Ok(status) => {
                    this.received.set(Instant::now());
                    this.show(&status);
                    this.status.replace(Some(status));
                    trace::event("status");
                }
                Err(error) => {
                    this.banner.set_title(&error);
                    this.banner.set_button_label(None);
                    this.banner.set_revealed(true);
                }
            }
        });
    }

    fn show(&self, status: &Status) {
        self.updating.set(true);
        for page in &*self.pages.borrow() {
            page.update(status);
        }
        self.updating.set(false);

        // What can be solved here goes first.
        let without_extension = status.display != Display::Extension;
        let warning = if without_extension {
            Some("The GNOME Shell extension is off. Mindo needs it to draw the wallpapers.")
        } else if status.folders.is_empty() {
            Some("Add a folder with images to begin.")
        } else {
            status.warnings.first().map(String::as_str)
        };
        self.banner.set_title(&glib::markup_escape_text(warning.unwrap_or_default()));
        self.banner.set_button_label(without_extension.then_some("Turn On"));
        self.banner.set_revealed(warning.is_some());
    }

    /// Whether a change in a widget comes from the user.
    fn is_by_user(&self) -> bool {
        !self.updating.get()
    }

    /// Asks the service for something, and then shows how everything is: after
    /// an error, the widgets go back to what is true.
    fn call(self: &Rc<Self>, method: &'static str, arguments: glib::Variant) {
        self.call_and_say(method, arguments, None);
    }

    fn call_and_say(
        self: &Rc<Self>,
        method: &'static str,
        arguments: glib::Variant,
        done: Option<String>,
    ) {
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            match bus::call(method, Some(arguments)).await {
                Ok(()) => {
                    if let Some(done) = done {
                        this.say(&done);
                    }
                }
                Err(error) => this.say(&error),
            }
            this.refresh();
        });
    }

    fn say(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(&glib::markup_escape_text(text)));
    }

    fn enable_extension(self: &Rc<Self>) {
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            match bus::enable_extension().await {
                // It tells the service, and the service tells this window.
                Ok(true) => {}
                Ok(false) => this.say("Log out and in again, so that GNOME finds the extension"),
                Err(error) => this.say(&error),
            }
        });
    }

    async fn choose_folder(&self, title: &str) -> Option<PathBuf> {
        let dialog = gtk::FileDialog::builder().title(title).modal(true).build();
        dialog.select_folder_future(Some(&self.window)).await.ok()?.path()
    }

    async fn choose_image(&self) -> Option<PathBuf> {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("Images"));
        filter.add_mime_type("image/jpeg");
        filter.add_mime_type("image/png");
        let filters = gio::ListStore::from_iter([filter]);
        let dialog = gtk::FileDialog::builder()
            .title("Choose an Image")
            .modal(true)
            .filters(&filters)
            .build();
        if let Some(status) = &*self.status.borrow()
            && let Some(folder) = status.folders.first()
        {
            dialog.set_initial_folder(Some(&gio::File::for_path(expand(folder))));
        }
        dialog.open_future(Some(&self.window)).await.ok()?.path()
    }
}

fn expand(path: &str) -> PathBuf {
    mindo_core::library::expand_home(Path::new(path))
}

/// With `~` instead of the home folder.
fn short(path: &str) -> String {
    match Path::new(path).strip_prefix(glib::home_dir()) {
        Ok(rest) => Path::new("~").join(rest).display().to_string(),
        Err(_) => path.to_owned(),
    }
}

fn file_name(path: &str) -> String {
    Path::new(path).file_name().unwrap_or_default().to_string_lossy().into_owned()
}

fn heading(title: &str) -> gtk::Label {
    gtk::Label::builder().label(title).xalign(0.0).css_classes(["title-2"]).build()
}

/// A scrolled column, as the preferences of GNOME.
fn column(title: &str, children: &[&gtk::Widget]) -> gtk::Widget {
    let column = gtk::Box::new(gtk::Orientation::Vertical, 24);
    column.set_margin_bottom(32);
    column.set_margin_start(32);
    column.set_margin_end(32);
    column.append(&heading(title));
    for child in children {
        column.append(*child);
    }
    let clamp =
        adw::Clamp::builder().maximum_size(860).tightening_threshold(860).child(&column).build();
    gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .child(&clamp)
        .build()
        .upcast()
}
