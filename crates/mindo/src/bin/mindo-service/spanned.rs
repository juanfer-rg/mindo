//! One wallpaper per monitor without the extension: a single image that covers
//! the whole desktop, with the `spanned` option of GNOME.
//!
//! This is the only part of Mindo that changes the wallpaper setting. What was
//! there is stored in a file first, and that file exists for as long as the
//! setting has to be restored, also after a crash.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::mpsc::{self, Sender},
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

use mindo_core::cache::{Part, compose};
use serde::{Deserialize, Serialize};

use crate::desktop::{self, PlacedMonitor};

const KEYS: [&str; 3] = ["picture-uri", "picture-uri-dark", "picture-options"];
const PREFIX: &str = "spanned-";

/// The user's own settings, as GSettings writes them, in the order of `KEYS`.
#[derive(Debug, Serialize, Deserialize)]
struct Original([String; 3]);

/// Composes and applies the images in its own thread.
pub struct Spanned {
    jobs: Option<Sender<Canvas>>,
    thread: Option<JoinHandle<()>>,
    dir: PathBuf,
}

/// The image to compose.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Canvas {
    pub parts: Vec<Part>,
    pub width: u32,
    pub height: u32,
}

impl Spanned {
    /// `dir` is where the composed image and the original setting are stored.
    pub fn start(dir: &Path) -> io::Result<Self> {
        let (jobs, inbox) = mpsc::channel::<Canvas>();
        let folder = dir.to_owned();
        let thread = thread::Builder::new().name("mindo-spanned".into()).spawn(move || {
            while let Ok(mut canvas) = inbox.recv() {
                // Only the last one matters.
                while let Ok(newer) = inbox.try_recv() {
                    canvas = newer;
                }
                if let Err(error) = show(&folder, &canvas) {
                    eprintln!("cannot set the wallpaper: {error}");
                }
            }
        })?;
        Ok(Self { jobs: Some(jobs), thread: Some(thread), dir: dir.into() })
    }

    pub fn show(&self, canvas: Canvas) {
        if let Some(jobs) = &self.jobs {
            let _ = jobs.send(canvas);
        }
    }
}

impl Drop for Spanned {
    fn drop(&mut self) {
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
        restore(&self.dir);
    }
}

/// Places each monitor's image as GNOME will cut it. The image has the
/// sharpness of the monitor with the highest scale.
pub fn canvas(monitors: &[PlacedMonitor], file_of: impl Fn(&str) -> Option<PathBuf>) -> Canvas {
    let left = monitors.iter().map(|m| m.x).min().unwrap_or(0);
    let top = monitors.iter().map(|m| m.y).min().unwrap_or(0);
    let scale = monitors.iter().map(|m| f64::from(m.info.width) / m.width).fold(1.0, f64::max);
    let round = |value: f64| value.round() as u32;

    let mut canvas = Canvas { parts: Vec::new(), width: 0, height: 0 };
    for monitor in monitors {
        let (x, y) = (f64::from(monitor.x - left), f64::from(monitor.y - top));
        let (x, right) = (round(x * scale), round((x + monitor.width) * scale));
        let (y, bottom) = (round(y * scale), round((y + monitor.height) * scale));
        canvas.width = canvas.width.max(right);
        canvas.height = canvas.height.max(bottom);
        if let Some(file) = file_of(&monitor.info.connector) {
            canvas.parts.push(Part { file, x, y, width: right - x, height: bottom - y });
        }
    }
    canvas
}

fn show(dir: &Path, canvas: &Canvas) -> Result<(), Box<dyn std::error::Error>> {
    let content = compose(&canvas.parts, canvas.width, canvas.height)?;
    fs::create_dir_all(dir)?;
    // GNOME only notices a new image if its name is new.
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis();
    let file = dir.join(format!("{PREFIX}{stamp}.jpg"));
    fs::write(&file, content)?;

    let current = [desktop::get(KEYS[0])?, desktop::get(KEYS[1])?, desktop::get(KEYS[2])?];
    // The user, or another program, may have chosen a wallpaper meanwhile.
    if !is_ours(dir, &current[0]) {
        fs::write(original_file(dir), serde_json::to_vec(&Original(current))?)?;
    }
    let uri = format!("'{}'", to_uri(&file));
    for (key, value) in KEYS.iter().zip([uri.as_str(), uri.as_str(), "'spanned'"]) {
        desktop::set(key, value)?;
    }
    remove_images(dir, Some(&file));
    Ok(())
}

/// Puts back the user's wallpaper, if Mindo had replaced it.
pub fn restore(dir: &Path) {
    let path = original_file(dir);
    let Ok(text) = fs::read(&path) else { return };
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let Original(values) = serde_json::from_slice(&text)?;
        // If it is no longer ours, the user has already chosen another one.
        if is_ours(dir, &desktop::get(KEYS[0])?) {
            for (key, value) in KEYS.iter().zip(&values) {
                desktop::set(key, value)?;
            }
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            let _ = fs::remove_file(&path);
            remove_images(dir, None);
        }
        // The file stays, to try again the next time.
        Err(error) => eprintln!("cannot restore the original wallpaper: {error}"),
    }
}

fn original_file(dir: &Path) -> PathBuf {
    dir.join("original-wallpaper.json")
}

fn is_ours(dir: &Path, value: &str) -> bool {
    value.trim_matches('\'').starts_with(&to_uri(&dir.join(PREFIX)))
}

fn remove_images(dir: &Path, except: Option<&Path>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with(PREFIX)
            && name.ends_with(".jpg")
            && Some(entry.path().as_path()) != except
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// Everything but the characters that never need it is escaped.
fn to_uri(path: &Path) -> String {
    let mut uri = String::from("file://");
    for &byte in path.as_os_str().as_encoded_bytes() {
        match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'.' | b'_' | b'~' => {
                uri.push(byte.into());
            }
            _ => uri.push_str(&format!("%{byte:02X}")),
        }
    }
    uri
}

#[cfg(test)]
mod tests {
    use mindo_core::MonitorInfo;

    use super::*;

    fn monitor(connector: &str, place: (i32, i32), size: (u32, u32), scale: f64) -> PlacedMonitor {
        let info = MonitorInfo {
            connector: connector.into(),
            vendor: String::new(),
            product: String::new(),
            serial: String::new(),
            width: size.0,
            height: size.1,
        };
        let (width, height) = (f64::from(size.0) / scale, f64::from(size.1) / scale);
        PlacedMonitor { info, x: place.0, y: place.1, width, height }
    }

    #[test]
    fn the_canvas_follows_the_scale_and_the_position() {
        let monitors = [
            monitor("eDP-1", (-1536, 216), (1920, 1080), 1.25),
            monitor("HDMI-1", (0, 0), (1920, 1080), 1.0),
        ];
        let canvas = canvas(&monitors, |connector| Some(connector.into()));
        assert_eq!((canvas.width, canvas.height), (4320, 1350));
        let place = |part: &Part| (part.x, part.y, part.width, part.height);
        assert_eq!(place(&canvas.parts[0]), (0, 270, 1920, 1080));
        assert_eq!(place(&canvas.parts[1]), (1920, 0, 2400, 1350));
    }

    #[test]
    fn recognises_its_own_images() {
        let dir = Path::new("/home/a b/ñ");
        let ours = format!("'{}'", to_uri(&dir.join("spanned-1.jpg")));
        assert_eq!(ours, "'file:///home/a%20b/%C3%B1/spanned-1.jpg'");
        assert!(is_ours(dir, &ours));
        assert!(!is_ours(dir, "'file:///usr/share/backgrounds/a.jpg'"));
    }
}
