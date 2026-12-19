//! The images the user likes, and the ones shown lately.

use std::{
    cell::RefCell,
    path::Path,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib};
use mindo::{Status, Wallpaper};

use super::{Context, Page, file_name, heading, thumbnails};

pub struct Favorites {
    page: gtk::Widget,
    views: adw::ViewStack,
    favorites: Images,
    recent: Images,
}

/// A grid that only creates the widgets on the screen.
struct Images {
    model: gtk::StringList,
    stack: gtk::Stack,
    /// Shared with the heart of every image.
    liked: Rc<RefCell<Vec<String>>>,
    hearts: Rc<RefCell<Vec<glib::WeakRef<gtk::ToggleButton>>>>,
}

impl Favorites {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let favorites = Images::new(
            context,
            "No Favorites Yet",
            "Mark an image with the heart in the recent ones, or in the picker with Ctrl+D. \
             The files stay where they are.",
        );
        let recent = Images::new(context, "Nothing Shown Yet", "");
        let views = adw::ViewStack::builder().vexpand(true).build();
        views.add_titled(&favorites.stack, Some("favorites"), "Favorites");
        views.add_titled(&recent.stack, Some("recent"), "Recently Shown");
        let title = heading("Favorites");
        title.set_margin_start(32);
        let switcher = adw::InlineViewSwitcher::builder()
            .stack(&views)
            .halign(gtk::Align::Center)
            .margin_top(6)
            .margin_bottom(6)
            .build();
        let page = gtk::Box::new(gtk::Orientation::Vertical, 6);
        page.append(&title);
        page.append(&switcher);
        page.append(&views);
        Rc::new(Self { page: page.upcast(), views, favorites, recent })
    }
}

impl Page for Favorites {
    fn widget(&self) -> gtk::Widget {
        self.page.clone()
    }

    fn update(&self, status: &Status) {
        // The first time, what has something to show.
        if self.recent.model.n_items() == 0 && status.favorites.is_empty() {
            self.views.set_visible_child_name("recent");
        }
        let newest: Vec<_> = status.favorites.iter().rev().cloned().collect();
        self.favorites.show(&newest, &status.favorites);
        self.recent.show(&status.recent, &status.favorites);
    }
}

impl Images {
    fn new(context: &Rc<Context>, empty: &str, hint: &str) -> Self {
        let model = gtk::StringList::new(&[]);
        let liked: Rc<RefCell<Vec<String>>> = Rc::default();
        let hearts: Rc<RefCell<Vec<glib::WeakRef<gtk::ToggleButton>>>> = Rc::default();

        let factory = gtk::SignalListItemFactory::new();
        let weak = Rc::downgrade(context);
        let known = Rc::clone(&hearts);
        factory.connect_setup(move |_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                set_up(item, &weak, &known);
            }
        });
        let weak = Rc::downgrade(context);
        let favorites = Rc::clone(&liked);
        factory.connect_bind(move |_, item| {
            let Some((picture, heart, image)) = parts(item) else { return };
            let Some(context) = weak.upgrade() else { return };
            picture.set_tooltip_text(Some(&file_name(&image)));
            context.thumbnails.show(&picture, Path::new(&image));
            heart.set_active(favorites.borrow().contains(&image));
        });
        let weak = Rc::downgrade(context);
        factory.connect_unbind(move |_, item| {
            if let (Some((picture, ..)), Some(context)) = (parts(item), weak.upgrade()) {
                context.thumbnails.clear(&picture);
            }
        });

        let grid = gtk::GridView::builder()
            .model(&gtk::NoSelection::new(Some(model.clone())))
            .factory(&factory)
            .min_columns(1)
            .max_columns(6)
            .single_click_activate(true)
            .margin_start(20)
            .margin_end(20)
            .css_classes(["flat-grid"])
            .build();
        grid.remove_css_class("view");
        let weak = Rc::downgrade(context);
        let images = model.clone();
        grid.connect_activate(move |grid, position| {
            if let (Some(context), Some(image)) = (weak.upgrade(), images.string(position)) {
                choose_place(&context, grid, &image);
            }
        });
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&grid)
            .build();
        let empty = adw::StatusPage::builder()
            .icon_name(mindo::HEART_ICON)
            .title(empty)
            .description(hint)
            .build();
        let stack = gtk::Stack::new();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&scrolled, Some("images"));
        Self { model, stack, liked, hearts }
    }

    fn show(&self, images: &[String], favorites: &[String]) {
        self.liked.replace(favorites.to_vec());
        let current: Vec<_> =
            (0..self.model.n_items()).filter_map(|i| self.model.string(i)).collect();
        if current != images {
            // Only what is different, to keep the position of the scroll.
            let same = current.iter().zip(images).take_while(|(a, b)| a == b).count();
            let rest = current[same..].iter().rev().zip(images[same..].iter().rev());
            let end = rest.take_while(|(a, b)| a == b).count();
            let new: Vec<_> = images[same..images.len() - end].iter().map(String::as_str).collect();
            self.model.splice(same as u32, (current.len() - same - end) as u32, &new);
        }
        // The ones that did not move.
        self.hearts.borrow_mut().retain(|heart| {
            let Some(heart) = heart.upgrade() else { return false };
            if let Some(image) = heart_image(&heart) {
                heart.set_active(favorites.contains(&image));
            }
            true
        });
        let name = if images.is_empty() { "empty" } else { "images" };
        self.stack.set_visible_child_name(name);
    }
}

fn set_up(
    item: &gtk::ListItem,
    context: &Weak<Context>,
    hearts: &RefCell<Vec<glib::WeakRef<gtk::ToggleButton>>>,
) {
    let picture = thumbnails::picture(200);
    let heart = gtk::ToggleButton::builder()
        .icon_name(mindo::HEART_ICON)
        .tooltip_text("Favorite")
        .halign(gtk::Align::End)
        .valign(gtk::Align::Start)
        .margin_top(8)
        .margin_end(8)
        .css_classes(["circular", "over-image"])
        .build();
    // It follows the status, and a click asks for the change.
    let draw = |heart: &gtk::ToggleButton| {
        heart.set_opacity(if heart.is_active() { 1.0 } else { 0.55 });
    };
    draw(&heart);
    heart.connect_active_notify(draw);
    let overlay = gtk::Overlay::builder().child(&picture).build();
    overlay.add_overlay(&heart);
    overlay.set_margin_top(6);
    overlay.set_margin_bottom(6);
    overlay.set_halign(gtk::Align::Center);
    item.set_child(Some(&overlay));

    hearts.borrow_mut().push(heart.downgrade());
    let (context, weak) = (Weak::clone(context), item.downgrade());
    // SAFETY: the same type is read in `heart_image`, and only there.
    unsafe { heart.set_data("item", weak.clone()) };
    heart.connect_clicked(move |heart| {
        let image = weak.upgrade().and_then(|item| image_of(&item));
        if let (Some(context), Some(image)) = (context.upgrade(), image) {
            context.call("SetFavorite", (image, heart.is_active()).to_variant());
        }
    });
}

fn heart_image(heart: &gtk::ToggleButton) -> Option<String> {
    // SAFETY: `set_up` stored this type with this name, and never replaces it.
    let item = unsafe { heart.data::<glib::WeakRef<gtk::ListItem>>("item")?.as_ref() };
    image_of(&item.upgrade()?)
}

fn image_of(item: &gtk::ListItem) -> Option<String> {
    Some(item.item()?.downcast::<gtk::StringObject>().ok()?.string().into())
}

fn parts(item: &glib::Object) -> Option<(gtk::Picture, gtk::ToggleButton, String)> {
    let item = item.downcast_ref::<gtk::ListItem>()?;
    let overlay = item.child()?.downcast::<gtk::Overlay>().ok()?;
    let picture = overlay.child()?.downcast().ok()?;
    let heart = overlay.last_child()?.downcast().ok()?;
    Some((picture, heart, image_of(item)?))
}

/// Asks where to show the image, until the next change.
fn choose_place(context: &Rc<Context>, grid: &gtk::GridView, image: &str) {
    let Some(wallpapers) = context.status.borrow().as_ref().map(|s| s.wallpapers.clone()) else {
        return;
    };
    let places = gio::Menu::new();
    let add = |label: &str, workspace: u32, monitor: &str| {
        let target = (image, workspace, monitor, label).to_variant();
        let item = gio::MenuItem::new(Some(label), None);
        item.set_action_and_target_value(Some("show.on"), Some(&target));
        places.append_item(&item);
    };
    for Wallpaper { workspace, monitor, .. } in &wallpapers {
        let label = match (workspace, monitor) {
            (Some(workspace), Some(monitor)) => format!("Workspace {workspace}, {monitor}"),
            (Some(workspace), None) => format!("Workspace {workspace}"),
            (None, monitor) => monitor.clone().unwrap_or_default(),
        };
        add(&label, workspace.unwrap_or(0), monitor.as_deref().unwrap_or_default());
    }
    if wallpapers.len() > 1 {
        add("Everywhere", 0, "");
    }
    let menu = gio::Menu::new();
    menu.append_section(Some("Show Until the Next Change On"), &places);

    let action = gio::SimpleAction::new("on", Some(glib::VariantTy::new("(suss)").unwrap()));
    let weak = Rc::downgrade(context);
    action.connect_activate(move |_, target| {
        let target = target.and_then(|t| t.get::<(String, u32, String, String)>());
        if let (Some(context), Some((image, workspace, monitor, label))) = (weak.upgrade(), target)
        {
            let done = format!("Applied to {}", label.to_lowercase());
            context.call_and_say(
                "SetWallpaper",
                (image, workspace, monitor).to_variant(),
                Some(done),
            );
        }
    });
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&action);

    let Some(anchor) = grid.focus_child().or_else(|| grid.first_child()) else { return };
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.insert_action_group("show", Some(&actions));
    popover.set_parent(&anchor);
    popover.connect_closed(|popover| {
        // The chosen action runs after closing.
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.unparent());
    });
    popover.popup();
}
