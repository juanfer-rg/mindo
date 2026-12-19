//! The shortcut of the picker. It belongs to the extension, which applies any
//! change at once.

use std::path::PathBuf;

use gtk::{gdk, gio, glib, prelude::*};
use mindo::EXTENSION;

pub const KEY: &str = "open-picker";
const SCHEMA: &str = "org.gnome.shell.extensions.mindo";

#[derive(Debug, PartialEq, Eq)]
pub enum Pressed {
    Cancel,
    Clear,
    Accept,
    /// Only modifiers, or a key that needs one.
    Incomplete,
    Other,
    Shortcut(gdk::Key, gdk::ModifierType),
}

/// The schema is in the folder of the extension, wherever it is installed.
pub fn settings() -> Option<gio::Settings> {
    let schema = std::iter::once(glib::user_data_dir())
        .chain(glib::system_data_dirs())
        .map(|data: PathBuf| data.join("gnome-shell/extensions").join(EXTENSION).join("schemas"))
        .filter(|folder| folder.join("gschemas.compiled").is_file())
        .find_map(|folder| {
            let default = gio::SettingsSchemaSource::default();
            let source =
                gio::SettingsSchemaSource::from_directory(folder, default.as_ref(), false).ok()?;
            source.lookup(SCHEMA, false)
        })?;
    Some(gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
}

pub fn current(settings: &gio::Settings) -> Option<String> {
    settings.strv(KEY).first().map(|text| normal(text)).filter(|text| !text.is_empty())
}

pub fn save(settings: &gio::Settings, accelerator: Option<&str>) -> Result<(), String> {
    let value: Vec<&str> = accelerator.into_iter().collect();
    settings.set_strv(KEY, value).map_err(|error| error.to_string())
}

/// What a person reads, such as `Super+W`.
pub fn label(accelerator: &str) -> String {
    match gtk::accelerator_parse(accelerator) {
        Some((key, modifiers)) => gtk::accelerator_get_label(key, modifiers).into(),
        None => accelerator.into(),
    }
}

/// The same shortcut is always written in the same way.
fn normal(accelerator: &str) -> String {
    let parsed = gtk::accelerator_parse(accelerator);
    parsed.map_or_else(String::new, |(key, modifiers)| gtk::accelerator_name(key, modifiers).into())
}

fn is_modifier(key: gdk::Key) -> bool {
    use gdk::Key;
    matches!(
        key,
        Key::Super_L
            | Key::Super_R
            | Key::Control_L
            | Key::Control_R
            | Key::Alt_L
            | Key::Alt_R
            | Key::Shift_L
            | Key::Shift_R
            | Key::Meta_L
            | Key::Meta_R
            | Key::Hyper_L
            | Key::Hyper_R
            | Key::ISO_Level3_Shift
            | Key::Caps_Lock
            | Key::Num_Lock
            | Key::VoidSymbol
    )
}

pub fn read(key: gdk::Key, modifiers: gdk::ModifierType) -> Pressed {
    use gdk::ModifierType as Modifier;
    let main = Modifier::SUPER_MASK | Modifier::CONTROL_MASK | Modifier::ALT_MASK;
    let modifiers = modifiers & (main | Modifier::SHIFT_MASK);
    if modifiers.is_empty() {
        match key {
            gdk::Key::Escape => return Pressed::Cancel,
            gdk::Key::BackSpace => return Pressed::Clear,
            gdk::Key::Return | gdk::Key::KP_Enter => return Pressed::Accept,
            _ => {}
        }
    }
    if matches!(key, gdk::Key::Tab | gdk::Key::ISO_Left_Tab) && !modifiers.intersects(main) {
        return Pressed::Other;
    }
    let is_function = (gdk::Key::F1..=gdk::Key::F35).contains(&key);
    let key = if key == gdk::Key::ISO_Left_Tab { gdk::Key::Tab } else { key.to_lower() };
    if !(modifiers.intersects(main) || is_function) || is_modifier(key) {
        return Pressed::Incomplete;
    }
    Pressed::Shortcut(key, modifiers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_become_shortcuts_only_with_a_modifier() {
        use gdk::{Key, ModifierType as Modifier};
        let (none, shift) = (Modifier::empty(), Modifier::SHIFT_MASK);
        for (key, modifiers, expected) in [
            (Key::b, Modifier::SUPER_MASK, Pressed::Shortcut(Key::b, Modifier::SUPER_MASK)),
            // Caps lock does not count.
            (
                Key::B,
                Modifier::SUPER_MASK | Modifier::LOCK_MASK,
                Pressed::Shortcut(Key::b, Modifier::SUPER_MASK),
            ),
            (
                Key::B,
                Modifier::SUPER_MASK | shift,
                Pressed::Shortcut(Key::b, Modifier::SUPER_MASK | shift),
            ),
            (Key::F9, none, Pressed::Shortcut(Key::F9, none)),
            (Key::b, none, Pressed::Incomplete),
            (Key::B, shift, Pressed::Incomplete),
            (Key::Super_L, Modifier::SUPER_MASK, Pressed::Incomplete),
            (Key::Escape, none, Pressed::Cancel),
            (Key::BackSpace, none, Pressed::Clear),
            (Key::Return, none, Pressed::Accept),
            (Key::Tab, none, Pressed::Other),
        ] {
            assert_eq!(read(key, modifiers), expected, "{key:?} {modifiers:?}");
        }
    }
}
