//! Timing for the tests. Set `MINDO_PICKER_TRACE` to a file to get it.

use std::{
    env,
    fs::{File, OpenOptions},
    io::Write,
    sync::{Mutex, OnceLock},
};

use gtk::{gdk, glib, prelude::*};

static OUTPUT: OnceLock<Option<Mutex<File>>> = OnceLock::new();

pub fn start() {
    let file = env::var_os("MINDO_PICKER_TRACE")
        .and_then(|path| OpenOptions::new().create(true).append(true).open(path).ok());
    let _ = OUTPUT.set(file.map(Mutex::new));
    event("start");
}

/// Writes the time, in microseconds of the monotonic clock, and the name.
pub fn event(name: &str) {
    write(glib::monotonic_time(), name);
}

fn write(time: i64, name: &str) {
    if let Some(Some(file)) = OUTPUT.get()
        && let Ok(mut file) = file.lock()
    {
        let _ = writeln!(file, "{time} {name}");
    }
}

/// Writes the name with the time at which the current frame reaches the screen.
pub fn when_presented(widget: &impl IsA<gtk::Widget>, name: &'static str) {
    if !matches!(OUTPUT.get(), Some(Some(_))) {
        return;
    }
    let Some(clock) = widget.frame_clock() else { return };
    let frame = clock.frame_counter();
    widget.add_tick_callback(move |_, clock| match clock.timings(frame) {
        Some(timings) if !timings.is_complete() => glib::ControlFlow::Continue,
        timings => {
            let time = timings.map_or(0, |timings| timings.presentation_time());
            write(time, name);
            glib::ControlFlow::Break
        }
    });
}

/// Writes when the previous frames reached the screen.
pub fn frame(clock: &gdk::FrameClock) {
    if !matches!(OUTPUT.get(), Some(Some(_))) {
        return;
    }
    // The presentation time arrives a few frames later.
    if let Some(timings) = clock.timings(clock.frame_counter() - 4)
        && timings.is_complete()
    {
        event(&format!("frame {} {}", timings.frame_time(), timings.presentation_time()));
    }
}
