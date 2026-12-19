use std::{
    cell::{Cell, RefCell},
    rc::{Rc, Weak},
    time::Duration,
};

use adw::prelude::*;
use gtk::glib;
use mindo::Status;
use mindo_core::{Interval, Mode, Order};

use super::{Context, Page, autostart, column, illustration};

/// Typing a number should not make a change for each digit.
const TYPING_DELAY: Duration = Duration::from_millis(500);
const UNITS: [(&str, &str); 3] = [("seconds", "s"), ("minutes", "m"), ("hours", "h")];

pub struct General {
    context: Weak<Context>,
    page: gtk::Widget,
    modes: [(Mode, gtk::ToggleButton); 3],
    automatic: adw::SwitchRow,
    number: gtk::SpinButton,
    unit: gtk::DropDown,
    typing: RefCell<Option<glib::SourceId>>,
    order: adw::ComboRow,
    autostart: adw::SwitchRow,
    setting_autostart: Cell<bool>,
}

impl General {
    pub fn new(context: &Rc<Context>) -> Rc<Self> {
        let cards = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        cards.set_homogeneous(true);
        let mut first: Option<gtk::ToggleButton> = None;
        let names = ["Per workspace", "Per monitor", "Combined"];
        let hints = [
            "One per workspace, the same on every monitor",
            "One per monitor, the same on every workspace",
            "One per workspace and monitor",
        ];
        let mut index = 0;
        let modes = Mode::ALL.map(|mode| {
            let card = gtk::Box::new(gtk::Orientation::Vertical, 12);
            card.append(&illustration::mode(mode));
            card.append(&gtk::Label::builder().label(names[index]).xalign(0.0).build());
            let button = gtk::ToggleButton::builder()
                .child(&card)
                .tooltip_text(hints[index])
                .css_classes(["flat", "mode-card"])
                .build();
            button.set_group(first.as_ref());
            first.get_or_insert_with(|| button.clone());
            cards.append(&button);
            index += 1;
            (mode, button)
        });
        let different = adw::PreferencesGroup::builder().title("Different Wallpapers").build();
        different.add(&cards);

        let automatic = adw::SwitchRow::builder().title("Change Automatically").build();
        let number = gtk::SpinButton::with_range(1.0, 99_999.0, 1.0);
        number.set_numeric(true);
        number.set_width_chars(4);
        number.set_valign(gtk::Align::Center);
        number.update_property(&[gtk::accessible::Property::Label("Time between changes")]);
        let unit = gtk::DropDown::from_strings(&UNITS.map(|(name, _)| name));
        unit.set_valign(gtk::Align::Center);
        unit.update_property(&[gtk::accessible::Property::Label("Unit of time")]);
        let every = adw::ActionRow::builder().title("Every").build();
        every.add_suffix(&number);
        every.add_suffix(&unit);
        let order = adw::ComboRow::builder()
            .title("Order")
            .model(&gtk::StringList::new(&["Random", "By name"]))
            .build();
        let changes = adw::PreferencesGroup::builder().title("Changes").build();
        changes.add(&automatic);
        changes.add(&every);
        changes.add(&order);

        let autostart = adw::SwitchRow::builder().title("Start With the Session").build();
        let system = adw::PreferencesGroup::builder().title("System").build();
        system.add(&autostart);

        let page =
            column("General", &[different.upcast_ref(), changes.upcast_ref(), system.upcast_ref()]);
        let this = Rc::new(Self {
            context: Rc::downgrade(context),
            page,
            modes,
            automatic,
            number,
            unit,
            typing: RefCell::default(),
            order,
            autostart,
            setting_autostart: Cell::default(),
        });
        this.connect();
        this.read_autostart();
        this
    }

    fn connect(self: &Rc<Self>) {
        for (mode, button) in &self.modes {
            let (context, mode) = (Weak::clone(&self.context), *mode);
            button.connect_toggled(move |button| {
                if button.is_active() {
                    ask(&context, "SetMode", (mode.to_string(),).to_variant());
                }
            });
        }
        let context = Weak::clone(&self.context);
        self.automatic.connect_active_notify(move |row| {
            let method = if row.is_active() { "Resume" } else { "Pause" };
            ask(&context, method, ().to_variant());
        });
        let this = Rc::downgrade(self);
        self.number.connect_value_changed(move |_| {
            if let Some(this) = this.upgrade() {
                this.interval_edited();
            }
        });
        let this = Rc::downgrade(self);
        self.unit.connect_selected_notify(move |_| {
            if let Some(this) = this.upgrade() {
                this.interval_edited();
            }
        });
        let context = Weak::clone(&self.context);
        self.order.connect_selected_notify(move |row| {
            let order = if row.selected() == 0 { "random" } else { "sequential" };
            ask(&context, "SetOrder", (order,).to_variant());
        });
        let this = Rc::downgrade(self);
        self.autostart.connect_active_notify(move |_| {
            if let Some(this) = this.upgrade() {
                this.save_autostart();
            }
        });

        // Only while the window is open, and it only draws when the text
        // changes.
        let this = Rc::downgrade(self);
        glib::timeout_add_seconds_local(1, move || match this.upgrade() {
            Some(this) => {
                this.show_countdown();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
    }

    fn interval_edited(self: &Rc<Self>) {
        if !self.context.upgrade().is_some_and(|context| context.is_by_user()) {
            return;
        }
        let this = Rc::downgrade(self);
        let timer = glib::timeout_add_local_once(TYPING_DELAY, move || {
            let Some(this) = this.upgrade() else { return };
            this.typing.take();
            let unit = UNITS[this.unit.selected() as usize % UNITS.len()].1;
            let interval = format!("{}{unit}", this.number.value_as_int());
            ask(&this.context, "SetInterval", (interval,).to_variant());
        });
        if let Some(previous) = self.typing.replace(Some(timer)) {
            previous.remove();
        }
    }

    fn show_countdown(&self) {
        let Some(context) = self.context.upgrade() else { return };
        let Some(status) = &*context.status.borrow() else { return };
        let text = match status.next_change_seconds {
            _ if status.paused => "Paused".into(),
            Some(seconds) => {
                format!("Next one in {}", left(seconds, context.received.get().elapsed().as_secs()))
            }
            None => "Waiting".into(),
        };
        if self.automatic.subtitle().as_deref() != Some(&text) {
            self.automatic.set_subtitle(&text);
        }
    }

    fn read_autostart(self: &Rc<Self>) {
        let this = Rc::clone(self);
        glib::spawn_future_local(async move {
            let state = autostart::is_enabled().await;
            this.setting_autostart.set(true);
            this.autostart.set_sensitive(state.is_ok());
            match state {
                Ok(enabled) => this.autostart.set_active(enabled),
                Err(error) => this.autostart.set_subtitle(&glib::markup_escape_text(&error)),
            }
            this.setting_autostart.set(false);
        });
    }

    fn save_autostart(self: &Rc<Self>) {
        if self.setting_autostart.get() {
            return;
        }
        let this = Rc::clone(self);
        let enable = self.autostart.is_active();
        glib::spawn_future_local(async move {
            if let Err(error) = autostart::set_enabled(enable).await {
                if let Some(context) = this.context.upgrade() {
                    context.say(&error);
                }
                this.read_autostart();
            }
        });
    }
}

impl Page for General {
    fn widget(&self) -> gtk::Widget {
        self.page.clone()
    }

    fn update(&self, status: &Status) {
        for (mode, button) in &self.modes {
            if *mode == status.mode {
                button.set_active(true);
            }
        }
        self.automatic.set_active(!status.paused);
        // What is being typed must not disappear.
        if self.typing.borrow().is_none() {
            let (number, unit) = split(status.interval);
            let shown = (self.number.value_as_int() as u64, self.unit.selected() as usize);
            // The service says 1h where the user wrote 60 minutes.
            let same = format!("{}{}", shown.0, UNITS[shown.1 % UNITS.len()].1).parse();
            if same != Ok(status.interval) {
                self.number.set_value(number as f64);
                self.unit.set_selected(unit as u32);
            }
        }
        self.order.set_selected(u32::from(status.order == Order::Sequential));
    }
}

fn ask(context: &Weak<Context>, method: &'static str, arguments: glib::Variant) {
    if let Some(context) = context.upgrade()
        && context.is_by_user()
    {
        context.call(method, arguments);
    }
}

/// The number, and the position of its unit.
fn split(interval: Interval) -> (u64, usize) {
    let text = interval.to_string();
    let digits = text.trim_end_matches(|c: char| !c.is_ascii_digit());
    let unit = UNITS.iter().position(|(_, unit)| text.ends_with(unit)).unwrap_or(0);
    (digits.parse().unwrap_or(1), unit)
}

fn left(seconds: u64, elapsed: u64) -> String {
    let plural = |n: u64, unit: &str| format!("{n} {unit}{}", if n == 1 { "" } else { "s" });
    match seconds.saturating_sub(elapsed) {
        s if s < 60 => plural(s, "second"),
        s if s < 3600 => plural(s.div_ceil(60), "minute"),
        s => match (s / 3600, s / 60 % 60) {
            (h, 0) => plural(h, "hour"),
            (h, m) => format!("{} {m} min", plural(h, "hour")),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn intervals_are_split_in_number_and_unit() {
        for (text, expected) in
            [("30s", (30, 0)), ("15m", (15, 1)), ("2h", (2, 2)), ("90s", (90, 0))]
        {
            assert_eq!(split(text.parse().unwrap()), expected);
        }
    }

    #[test]
    fn the_time_left_is_rounded_up() {
        for (seconds, elapsed, text) in [
            (41, 0, "41 seconds"),
            (10, 9, "1 second"),
            (5, 9, "0 seconds"),
            (61, 0, "2 minutes"),
            (900, 300, "10 minutes"),
            (7200, 0, "2 hours"),
            (3900, 0, "1 hour 5 min"),
        ] {
            assert_eq!(left(seconds, elapsed), text);
        }
    }
}
