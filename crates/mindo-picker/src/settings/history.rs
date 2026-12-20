//! The images shown lately, to show one again.

use std::{
    path::Path,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::{gio, glib};
use mindo::{Status, Wallpaper};
use mindo_core::engine::RECENT_LENGTH;

use super::{Context, Page, file_name, heading, thumbnails};

/// A grid that only creates the widgets on the screen.
pub struct History {
    page: gtk::Widget,
    model: gtk::StringList,
    stack: gtk::Stack,
}

impl History {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let model = gtk::StringList::new(&[]);
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                let picture = thumbnails::picture(200);
                picture.set_margin_top(6);
                picture.set_margin_bottom(6);
                picture.set_halign(gtk::Align::Center);
                item.set_child(Some(&picture));
            }
        });
        let weak = Rc::downgrade(context);
        factory.connect_bind(move |_, item| {
            if let (Some((picture, image)), Some(context)) = (parts(item), weak.upgrade()) {
                picture.set_tooltip_text(Some(&file_name(&image)));
                context.thumbnails.show(&picture, Path::new(&image));
            }
        });
        let weak = Rc::downgrade(context);
        factory.connect_unbind(move |_, item| {
            if let (Some((picture, _)), Some(context)) = (parts(item), weak.upgrade()) {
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
        let weak: Weak<Context> = Rc::downgrade(context);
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
            .icon_name("document-open-recent-symbolic")
            .title("Nothing Shown Yet")
            .build();
        let stack = gtk::Stack::builder().vexpand(true).build();
        stack.add_named(&empty, Some("empty"));
        stack.add_named(&scrolled, Some("images"));

        let title = heading("History");
        title.set_margin_start(32);
        let page = gtk::Box::new(gtk::Orientation::Vertical, 12);
        page.append(&title);
        let limit = gtk::Label::builder()
            .label(format!("Up to {RECENT_LENGTH} images, the latest first"))
            .xalign(0.0)
            .wrap(true)
            .margin_start(32)
            .margin_end(32)
            .css_classes(["dim-label"])
            .build();
        page.append(&limit);
        page.append(&stack);
        Rc::new(Self { page: page.upcast(), model, stack })
    }
}

impl Page for History {
    fn widget(&self) -> gtk::Widget {
        self.page.clone()
    }

    fn update(&self, status: &Status) {
        let images = &status.recent;
        let current: Vec<_> =
            (0..self.model.n_items()).filter_map(|i| self.model.string(i)).collect();
        if current != *images {
            // Only what is different, to keep the position of the scroll.
            let same = current.iter().zip(images).take_while(|(a, b)| a == b).count();
            let rest = current[same..].iter().rev().zip(images[same..].iter().rev());
            let end = rest.take_while(|(a, b)| a == b).count();
            let new: Vec<_> = images[same..images.len() - end].iter().map(String::as_str).collect();
            self.model.splice(same as u32, (current.len() - same - end) as u32, &new);
        }
        let name = if images.is_empty() { "empty" } else { "images" };
        self.stack.set_visible_child_name(name);
    }
}

fn parts(item: &glib::Object) -> Option<(gtk::Picture, String)> {
    let item = item.downcast_ref::<gtk::ListItem>()?;
    let image = item.item()?.downcast::<gtk::StringObject>().ok()?.string().into();
    Some((item.child()?.downcast().ok()?, image))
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
