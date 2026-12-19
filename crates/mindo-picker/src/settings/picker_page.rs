use std::rc::{Rc, Weak};

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use mindo::Status;

use super::{Context, Page, column, shortcut};
use crate::bus;

pub struct PickerPage {
    context: Weak<Context>,
    page: gtk::Widget,
    /// `None` while the extension is not installed.
    settings: Option<gio::Settings>,
    keys: gtk::Label,
    remove: gtk::Button,
    blur: adw::SwitchRow,
}

impl PickerPage {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let keys = gtk::Label::builder().valign(gtk::Align::Center).build();
        let change = gtk::Button::builder().label("Change…").valign(gtk::Align::Center).build();
        let remove = gtk::Button::builder()
            .icon_name("edit-clear-symbolic")
            .tooltip_text("Use no shortcut")
            .valign(gtk::Align::Center)
            .css_classes(["flat"])
            .build();
        let row = adw::ActionRow::builder().title("Shortcut").build();
        row.add_suffix(&keys);
        row.add_suffix(&remove);
        row.add_suffix(&change);
        let blur = adw::SwitchRow::builder()
            .title("Blur the Preview")
            .subtitle("The selected image, behind the others")
            .build();
        let group = adw::PreferencesGroup::builder()
            .description("A full screen view of all your images, to choose one for any place")
            .build();
        group.add(&row);
        group.add(&blur);
        let open = adw::ButtonRow::builder().title("Open the Picker").build();
        let actions = adw::PreferencesGroup::new();
        actions.add(&open);

        let settings = shortcut::settings();
        if settings.is_none() {
            row.set_sensitive(false);
            row.set_subtitle("The GNOME Shell extension is not installed");
        }
        let this = Rc::new(Self {
            context: Rc::downgrade(context),
            page: column("Picker", &[group.upcast_ref(), actions.upcast_ref()]),
            settings,
            keys,
            remove,
            blur,
        });

        if let Some(settings) = &this.settings {
            let weak = Rc::downgrade(&this);
            settings.connect_changed(Some(shortcut::KEY), move |_, _| {
                if let Some(this) = weak.upgrade() {
                    this.show_shortcut();
                }
            });
        }
        this.show_shortcut();
        let weak = Rc::downgrade(&this);
        this.remove.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.save(None);
            }
        });
        let weak = Rc::downgrade(&this);
        change.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.ask_for_shortcut();
            }
        });
        let weak = Rc::downgrade(context);
        this.blur.connect_active_notify(move |row| {
            if let Some(context) = weak.upgrade()
                && context.is_by_user()
            {
                context.call("SetPickerBlur", (row.is_active(),).to_variant());
            }
        });
        let weak = Rc::downgrade(context);
        open.connect_activated(move |_| {
            let Some(context) = weak.upgrade() else { return };
            glib::spawn_future_local(async move {
                if let Err(error) = bus::open_picker().await {
                    context.say(&error);
                }
            });
        });
        this
    }

    fn current(&self) -> Option<String> {
        self.settings.as_ref().and_then(shortcut::current)
    }

    fn show_shortcut(&self) {
        let current = self.current();
        let label = current.as_deref().map_or_else(|| "None".into(), shortcut::label);
        self.keys.set_label(&label);
        self.keys.set_css_classes(if current.is_some() { &["keycap"] } else { &["dim-label"] });
        self.remove.set_visible(current.is_some());
    }

    fn save(&self, accelerator: Option<&str>) {
        // The extension listens to this setting, so it works at once.
        if let Some(settings) = &self.settings
            && let Err(error) = shortcut::save(settings, accelerator)
            && let Some(context) = self.context.upgrade()
        {
            context.say(&error);
        }
    }

    fn ask_for_shortcut(self: &Rc<Self>) {
        let Some(context) = self.context.upgrade() else { return };
        let keys = gtk::Label::builder().label("…").css_classes(["title-2"]).build();
        let dialog = adw::AlertDialog::builder()
            .heading("Press the New Shortcut")
            .body("With Super, Ctrl or Alt. Esc cancels and Backspace leaves it without any.")
            .extra_child(&keys)
            .close_response("cancel")
            .build();
        dialog.add_responses(&[("cancel", "Cancel"), ("set", "Set")]);
        dialog.set_response_appearance("set", adw::ResponseAppearance::Suggested);
        dialog.set_response_enabled("set", false);

        // Otherwise the desktop would act on the shortcuts it already has.
        let surface = context.window.surface().and_downcast::<gdk::Toplevel>();
        if let Some(surface) = &surface {
            surface.inhibit_system_shortcuts(None::<&gdk::Event>);
        }
        let controller = gtk::EventControllerKey::new();
        controller.set_propagation_phase(gtk::PropagationPhase::Capture);
        let chosen: Rc<std::cell::RefCell<Option<String>>> = Rc::default();
        let (weak, result) = (Rc::downgrade(self), Rc::clone(&chosen));
        let view = dialog.downgrade();
        controller.connect_key_pressed(move |_, key, _, modifiers| {
            let (Some(this), Some(dialog)) = (weak.upgrade(), view.upgrade()) else {
                return glib::Propagation::Proceed;
            };
            match shortcut::read(key, modifiers) {
                shortcut::Pressed::Cancel => {
                    dialog.close();
                }
                shortcut::Pressed::Clear => {
                    this.save(None);
                    dialog.close();
                }
                shortcut::Pressed::Accept if dialog.is_response_enabled("set") => {
                    if let Some(new) = &*result.borrow() {
                        this.save(Some(new));
                    }
                    dialog.close();
                }
                // The one in use is not accepted, and another can be tried.
                shortcut::Pressed::Accept if result.borrow().is_some() => {}
                // The keys of the dialog itself, such as Tab.
                shortcut::Pressed::Accept | shortcut::Pressed::Other => {
                    return glib::Propagation::Proceed;
                }
                shortcut::Pressed::Incomplete => {}
                shortcut::Pressed::Shortcut(key, modifiers) => {
                    let new: String = gtk::accelerator_name(key, modifiers).into();
                    keys.set_label(&shortcut::label(&new));
                    result.replace(Some(new.clone()));
                    let is_current = this.current().as_ref() == Some(&new);
                    let (keys, result) = (keys.clone(), Rc::clone(&result));
                    glib::spawn_future_local(async move {
                        let free = is_current || bus::is_shortcut_free(&new).await.unwrap_or(true);
                        // Another one may have been pressed meanwhile.
                        if result.borrow().as_ref() == Some(&new) {
                            dialog.set_response_enabled("set", free);
                            if !free {
                                keys.set_label(&format!(
                                    "{} is already in use",
                                    shortcut::label(&new)
                                ));
                            }
                        }
                    });
                }
            }
            glib::Propagation::Stop
        });
        dialog.add_controller(controller);
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            let answer = dialog.choose_future(Some(&context.window)).await;
            if answer == "set" {
                this.save(chosen.borrow().as_deref());
            }
            if let Some(surface) = surface {
                surface.restore_system_shortcuts();
            }
        });
    }
}

impl Page for PickerPage {
    fn widget(&self) -> gtk::Widget {
        self.page.clone()
    }

    fn update(&self, status: &Status) {
        self.blur.set_active(status.picker_blur);
    }
}
