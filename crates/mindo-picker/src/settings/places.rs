//! What each workspace, each monitor or each combination shows, and where it
//! takes it from.

use std::{
    cell::RefCell,
    path::Path,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib};
use mindo::{Status, Wallpaper};
use mindo_core::{Mode, Source};

use super::{Context, Page, column, file_name, thumbnails};

pub struct Places {
    context: Weak<Context>,
    page: gtk::Widget,
    group: adw::PreferencesGroup,
    content: RefCell<Option<gtk::Widget>>,
    /// What is on display, to leave it alone when nothing changes.
    shown: RefCell<Option<Shown>>,
}

#[derive(PartialEq)]
struct Shown {
    mode: Mode,
    wallpapers: Vec<Wallpaper>,
    favorites: Vec<String>,
}

impl Places {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let group = adw::PreferencesGroup::new();
        let page = column("Places", &[group.upcast_ref()]);
        Rc::new(Self {
            context: Rc::downgrade(context),
            page,
            group,
            content: RefCell::default(),
            shown: RefCell::default(),
        })
    }

    fn list(&self, context: &Rc<Context>, status: &Status) -> gtk::Widget {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::None)
            .css_classes(["boxed-list"])
            .build();
        for wallpaper in &status.wallpapers {
            let picture = thumbnails::picture(160);
            context.thumbnails.show(&picture, Path::new(&wallpaper.image));
            let row = adw::ActionRow::builder()
                .title(glib::markup_escape_text(&title(wallpaper)))
                .subtitle(glib::markup_escape_text(&describe(wallpaper.source.as_ref())))
                .build();
            row.set_tooltip_text(Some(&file_name(&wallpaper.image)));
            let framed = thumbnails::framed(&picture, 160);
            framed.set_margin_top(8);
            framed.set_margin_bottom(8);
            row.add_prefix(&framed);
            let button = menu_button(context, wallpaper, &status.favorites);
            button.set_icon_name("view-more-symbolic");
            button.set_valign(gtk::Align::Center);
            button.add_css_class("flat");
            row.add_suffix(&button);
            row.set_activatable_widget(Some(&button));
            list.append(&row);
        }
        list.upcast()
    }

    /// Workspaces from top to bottom and monitors from left to right.
    fn grid(&self, context: &Rc<Context>, status: &Status) -> gtk::Widget {
        let grid = gtk::Grid::builder().row_spacing(12).column_spacing(12).build();
        let mut monitors: Vec<&str> = Vec::new();
        let mut workspaces = Vec::new();
        for wallpaper in &status.wallpapers {
            let (Some(workspace), Some(monitor)) = (wallpaper.workspace, &wallpaper.monitor) else {
                continue;
            };
            let column = position(&mut monitors, monitor.as_str());
            let row = position(&mut workspaces, workspace);

            let picture = thumbnails::picture(200);
            context.thumbnails.show(&picture, Path::new(&wallpaper.image));
            let label = gtk::Label::builder()
                .label(describe(wallpaper.source.as_ref()))
                .ellipsize(gtk::pango::EllipsizeMode::Middle)
                .max_width_chars(24)
                .css_classes(["caption"])
                .build();
            let card = gtk::Box::new(gtk::Orientation::Vertical, 6);
            card.append(&thumbnails::framed(&picture, 200));
            card.append(&label);
            let button = menu_button(context, wallpaper, &status.favorites);
            button.set_child(Some(&card));
            button.set_tooltip_text(Some(&file_name(&wallpaper.image)));
            button.update_property(&[gtk::accessible::Property::Label(&title(wallpaper))]);
            for class in ["flat", "place"] {
                button.add_css_class(class);
            }
            grid.attach(&button, column + 1, row + 1, 1, 1);
        }
        let heading =
            |text: &str| gtk::Label::builder().label(text).css_classes(["heading"]).build();
        for (column, monitor) in monitors.iter().enumerate() {
            grid.attach(&heading(monitor), column as i32 + 1, 0, 1, 1);
        }
        for (row, workspace) in workspaces.iter().enumerate() {
            let label = heading(&format!("Workspace {workspace}"));
            label.set_margin_end(6);
            grid.attach(&label, 0, row as i32 + 1, 1, 1);
        }
        // With many monitors it is wider than the window.
        gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .child(&grid)
            .build()
            .upcast()
    }
}

impl Page for Places {
    fn widget(&self) -> gtk::Widget {
        self.page.clone()
    }

    fn update(&self, status: &Status) {
        let Some(context) = self.context.upgrade() else { return };
        let new = Shown {
            mode: status.mode,
            wallpapers: status.wallpapers.clone(),
            favorites: status.favorites.clone(),
        };
        if self.shown.borrow().as_ref() == Some(&new) {
            return;
        }
        self.shown.replace(Some(new));
        self.group.set_description(Some(
            "Each place uses the general folders, unless you choose something else for it. \
             A fixed image stays until you change it here.",
        ));
        let content = if status.wallpapers.is_empty() {
            adw::StatusPage::builder()
                .icon_name("video-display-symbolic")
                .title("Nothing to Show Yet")
                .build()
                .upcast()
        } else if status.mode == Mode::Combined {
            self.grid(&context, status)
        } else {
            self.list(&context, status)
        };
        self.group.add(&content);
        if let Some(old) = self.content.replace(Some(content)) {
            self.group.remove(&old);
        }
    }
}

/// The button with everything that can be done with one place.
fn menu_button(
    context: &Rc<Context>,
    wallpaper: &Wallpaper,
    favorites: &[String],
) -> gtk::MenuButton {
    let source = gio::Menu::new();
    for (label, kind) in [
        ("General Folders", "general"),
        ("Keep This Wallpaper", "keep"),
        ("Choose an Image…", "image"),
        ("Choose a Folder…", "folder"),
        ("Favorites", "favorites"),
    ] {
        source.append(Some(label), Some(&format!("place.source::{kind}")));
    }
    let image = gio::Menu::new();
    image.append(Some("Favorite"), Some("place.favorite"));
    let menu = gio::Menu::new();
    menu.append_section(Some(&title(wallpaper)), &source);
    menu.append_section(Some(&file_name(&wallpaper.image)), &image);

    let is_favorite = favorites.contains(&wallpaper.image);
    let favorite = gio::SimpleAction::new_stateful("favorite", None, &is_favorite.to_variant());
    let weak = Rc::downgrade(context);
    let path = wallpaper.image.clone();
    favorite.connect_activate(move |_, _| {
        if let Some(context) = weak.upgrade() {
            context.call("SetFavorite", (path.as_str(), !is_favorite).to_variant());
        }
    });
    let kind = match &wallpaper.source {
        None => "general",
        Some(Source::Image(_)) => "keep",
        Some(Source::Folder(_)) => "folder",
        Some(Source::Favorites) => "favorites",
    };
    let text = Some(glib::VariantTy::STRING);
    let choose = gio::SimpleAction::new_stateful("source", text, &kind.to_variant());
    let weak = Rc::downgrade(context);
    let wallpaper = wallpaper.clone();
    choose.connect_activate(move |_, kind| {
        let (Some(context), Some(kind)) = (weak.upgrade(), kind.and_then(|k| k.get::<String>()))
        else {
            return;
        };
        glib::spawn_future_local(set_source(context, kind, wallpaper.clone()));
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&favorite);
    actions.add_action(&choose);
    let button = gtk::MenuButton::builder().menu_model(&menu).build();
    button.insert_action_group("place", Some(&actions));
    button
}

async fn set_source(context: Rc<Context>, kind: String, wallpaper: Wallpaper) {
    let chosen = match kind.as_str() {
        "keep" => Some(wallpaper.image.clone().into()),
        "image" => context.choose_image().await,
        "folder" => context.choose_folder("Choose a Folder for This Place").await,
        _ => Some(Default::default()),
    };
    // The user closed the dialog.
    let Some(path) = chosen else { return };
    let kind = if kind == "keep" { "image" } else { &kind };
    let monitor = wallpaper.monitor.clone().unwrap_or_default();
    let place = (kind, path.to_string_lossy().as_ref(), wallpaper.workspace.unwrap_or(0), monitor)
        .to_variant();
    context.call("SetPlace", place);
}

fn title(wallpaper: &Wallpaper) -> String {
    match (wallpaper.workspace, &wallpaper.monitor) {
        (Some(workspace), Some(monitor)) => format!("Workspace {workspace}, {monitor}"),
        (Some(workspace), None) => format!("Workspace {workspace}"),
        (None, Some(monitor)) => monitor.clone(),
        (None, None) => "Everywhere".into(),
    }
}

fn describe(source: Option<&Source>) -> String {
    match source {
        None => "General folders".into(),
        Some(Source::Image(_)) => "Fixed image".into(),
        Some(Source::Folder(folder)) => format!("Folder: {}", file_name(&folder.to_string_lossy())),
        Some(Source::Favorites) => "Favorites".into(),
    }
}

/// Where the value is in the list, adding it if it is new.
fn position<T: PartialEq>(list: &mut Vec<T>, value: T) -> i32 {
    let found = list.iter().position(|known| *known == value).unwrap_or_else(|| {
        list.push(value);
        list.len() - 1
    });
    found as i32
}
