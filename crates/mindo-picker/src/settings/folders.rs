use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use adw::prelude::*;
use gtk::glib;
use mindo::Status;
use mindo_core::{MAX_FOLDERS, variety};

use crate::bus;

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

        let variety = adw::PreferencesGroup::builder()
            .title("Variety")
            .description("Use the local folders that you had there. Nothing changes in Variety.")
            .visible(variety::config_file().is_file())
            .build();
        let import = adw::ButtonRow::builder().title("Import Folders…").build();
        variety.add(&import);

        let page = column("Folders", &[group.upcast_ref(), variety.upcast_ref()]);
        let weak = Rc::downgrade(context);
        add.connect_clicked(move |_| {
            let Some(context) = weak.upgrade() else { return };
            glib::spawn_future_local(async move {
                if let Some(folder) = context.choose_folder("Add a Folder With Images").await {
                    context.call("AddFolder", (folder.to_string_lossy().as_ref(),).to_variant());
                }
            });
        });
        let weak = Rc::downgrade(context);
        import.connect_activated(move |_| {
            if let Some(context) = weak.upgrade() {
                import_from_variety(&context);
            }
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

fn import_from_variety(context: &Rc<Context>) {
    let known: Vec<_> = context
        .status
        .borrow()
        .iter()
        .flat_map(|status| &status.folders)
        .map(|folder| expand(folder))
        .collect();
    let mut found = variety::folders();
    found.retain(|folder| !known.contains(&folder.path));
    if found.is_empty() {
        return context.say("Mindo already uses all the folders of Variety");
    }

    let group = adw::PreferencesGroup::new();
    let mut choices = Vec::new();
    for folder in found {
        let path = folder.path.to_string_lossy().into_owned();
        let row = adw::SwitchRow::builder()
            .title(glib::markup_escape_text(&short(&path)))
            .subtitle(if folder.enabled { "In use in Variety" } else { "Off in Variety" })
            .active(folder.enabled)
            .build();
        group.add(&row);
        choices.push((path, row));
    }
    let dialog = adw::AlertDialog::builder()
        .heading("Import From Variety")
        .extra_child(&group)
        .close_response("cancel")
        .default_response("import")
        .build();
    dialog.add_responses(&[("cancel", "Cancel"), ("import", "Import")]);
    dialog.set_response_appearance("import", adw::ResponseAppearance::Suggested);
    let context = Rc::clone(context);
    glib::spawn_future_local(async move {
        if dialog.choose_future(Some(&context.window)).await != "import" {
            return;
        }
        let (mut added, mut missing) = (0, Vec::new());
        for (path, _) in choices.iter().filter(|(_, row)| row.is_active()) {
            match bus::call("AddFolder", Some((path.as_str(),).to_variant())).await {
                Ok(()) => added += 1,
                Err(error) => missing.push(format!("{}\n{error}", short(path))),
            }
        }
        context.refresh();
        if !missing.is_empty() {
            let dialog = adw::AlertDialog::builder()
                .heading("Some Folders Were Not Added")
                .body(missing.join("\n\n"))
                .build();
            dialog.add_response("close", "Close");
            dialog.present(Some(&context.window));
        } else if added > 0 {
            context.say(if added == 1 { "Folder added" } else { "Folders added" });
        }
    });
}
