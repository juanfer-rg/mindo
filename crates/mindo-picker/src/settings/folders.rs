use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::glib;
use mindo::Status;
use mindo_core::MAX_FOLDERS;

use super::{Context, Page, column, expand, file_name, short};

pub struct Folders {
    context: Weak<Context>,
    page: gtk::Widget,
    group: adw::PreferencesGroup,
    rows: RefCell<Vec<gtk::Widget>>,
    shown: RefCell<Option<Vec<String>>>,
}

impl Folders {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let group = adw::PreferencesGroup::builder().title("General Folders").build();
        let add = gtk::Button::builder()
            .child(
                &adw::ButtonContent::builder().icon_name("list-add-symbolic").label("Add").build(),
            )
            .css_classes(["flat"])
            .build();
        group.set_header_suffix(Some(&add));

        let page = column("Folders", &[group.upcast_ref()]);
        let weak = Rc::downgrade(context);
        add.connect_clicked(move |_| {
            let Some(context) = weak.upgrade() else { return };
            glib::spawn_future_local(async move {
                if let Some(folder) = context.choose_folder("Add a Folder With Images").await {
                    context.call("AddFolder", (folder.to_string_lossy().as_ref(),).to_variant());
                }
            });
        });
        Rc::new(Self {
            context: Rc::downgrade(context),
            page,
            group,
            rows: RefCell::default(),
            shown: RefCell::default(),
        })
    }

    fn row(&self, folder: &str) -> gtk::Widget {
        let row = adw::ActionRow::builder()
            .title(glib::markup_escape_text(&file_name(folder)))
            .subtitle(glib::markup_escape_text(&short(folder)))
            .build();
        let remove = gtk::Button::builder()
            .icon_name("user-trash-symbolic")
            .tooltip_text("Stop using this folder. Its images are not touched")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let (context, folder) = (Weak::clone(&self.context), expand(folder));
        remove.connect_clicked(move |_| {
            if let Some(context) = context.upgrade() {
                context.call("RemoveFolder", (folder.to_string_lossy().as_ref(),).to_variant());
            }
        });
        row.add_suffix(&remove);
        row.upcast()
    }
}

impl Page for Folders {
    fn widget(&self) -> gtk::Widget {
        self.page.clone()
    }

    fn update(&self, status: &Status) {
        let count = match status.images {
            1 => "1 image".into(),
            count => format!("{count} images"),
        };
        self.group.set_description(Some(&format!(
            "{count}, including the folders inside. {} of {MAX_FOLDERS} folders in use, \
             counting the ones of Places.",
            status.folders_read
        )));
        if self.shown.borrow().as_ref() == Some(&status.folders) {
            return;
        }
        let mut rows: Vec<_> = status.folders.iter().map(|folder| self.row(folder)).collect();
        if rows.is_empty() {
            rows.push(adw::ActionRow::builder().title("No folders yet").build().upcast());
        }
        for row in self.rows.take() {
            self.group.remove(&row);
        }
        for row in &rows {
            self.group.add(row);
        }
        self.rows.replace(rows);
        self.shown.replace(Some(status.folders.clone()));
    }
}
