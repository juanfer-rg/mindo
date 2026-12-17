//! The background service of Mindo. It decides which wallpaper goes where and
//! prepares the images; the GNOME Shell extension draws them.
//!
//! A single thread owns all the state and sleeps until an event arrives or a
//! deadline is due. Everything else only sends it events.

mod bus;
mod desktop;
mod service;
mod spanned;
mod timer;
mod watcher;

use std::{process::ExitCode, sync::mpsc, thread};

use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    iterator::Signals,
};

use service::{Event, Service};

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mindo-service: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let (events, inbox) = mpsc::channel();

    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    let sender = events.clone();
    thread::Builder::new().name("mindo-signals".into()).spawn(move || {
        if signals.forever().next().is_some() {
            let _ = sender.send(Event::Stop);
        }
    })?;

    let bus = bus::connect(&events)?;
    Service::new(bus, events)?.run(&inbox);
    Ok(())
}
