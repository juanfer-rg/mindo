//! Runs the real programs on a private bus, with their own folders. The test
//! plays the part of the extension, of GNOME's monitor service and of Variety.

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader},
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::mpsc::{self, Receiver},
    thread,
    time::{Duration, Instant},
};

use image::{Rgb, RgbImage};
use mindo::{BUS_NAME, CONTROL_INTERFACE, Display, OBJECT_PATH, SHELL_INTERFACE, Status};
use mindo_core::{Mode, Source};
use tempfile::TempDir;
use zbus::{
    Connection, MessageStream, OwnedVariant, connection, export::futures_core::Stream, interface,
};

type Row = (u32, String, String);
type Monitor = (&'static str, &'static str, &'static str, &'static str, u32, u32);

const LAPTOP: Monitor = ("eDP-1", "ACM", "Panel", "0x00000000", 320, 180);
const EXTERNAL: Monitor = ("HDMI-1", "ACM", "Display", "A1", 400, 300);

struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Session {
    // Dropped in this order: the service before its bus and its folders.
    service: Option<Process>,
    bus: Connection,
    _daemon: Process,
    address: String,
    dir: TempDir,
}

impl Session {
    fn new(images: usize) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("bus.conf");
        let text = format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\">\
             <busconfig><type>session</type><listen>unix:dir={}</listen>\
             <policy context=\"default\"><allow send_destination=\"*\" eavesdrop=\"true\"/>\
             <allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            dir.path().display()
        );
        fs::write(&config, text).unwrap();
        let mut daemon = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("these tests need dbus-daemon");
        let mut address = String::new();
        BufReader::new(daemon.stdout.take().unwrap()).read_line(&mut address).unwrap();
        let address = address.trim().to_owned();
        let bus = zbus::block_on(connection::Builder::address(address.as_str()).build()).unwrap();

        let session = Self { service: None, bus, _daemon: Process(daemon), address, dir };
        fs::create_dir(session.pictures()).unwrap();
        for number in 1..=images {
            session.add_image(&format!("{number:02}.png"));
        }
        let folder = session.pictures().display().to_string();
        session.write_config(&format!("folders = [{folder:?}]\norder = \"sequential\""));
        session
    }

    fn pictures(&self) -> PathBuf {
        self.dir.path().join("pictures")
    }

    fn add_image(&self, name: &str) -> PathBuf {
        let shade = name.bytes().fold(0u8, |sum, byte| sum.wrapping_mul(7).wrapping_add(byte));
        let path = self.pictures().join(name);
        RgbImage::from_pixel(800, 600, Rgb([shade, 255 - shade, 90])).save(&path).unwrap();
        path
    }

    fn write_config(&self, text: &str) {
        let path = self.dir.path().join("config/mindo/config.toml");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn state_file(&self) -> PathBuf {
        self.dir.path().join("state/mindo/state.json")
    }

    fn command(&self, program: &str) -> Command {
        let root = self.dir.path();
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap())
            .env("HOME", root)
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("XDG_RUNTIME_DIR", root)
            .env("DBUS_SESSION_BUS_ADDRESS", &self.address)
            // Settings in a plain file, away from the real ones.
            .env("GSETTINGS_BACKEND", "keyfile");
        command
    }

    fn start(&mut self) {
        let mut command = self.command(env!("CARGO_BIN_EXE_mindo-service"));
        // SAFETY: a plain system call, allowed between fork and exec. It
        // avoids leaving the service behind if the test is killed.
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGKILL);
                Ok(())
            })
        };
        self.service = Some(Process(command.spawn().unwrap()));
        wait_for("the service", || self.has_owner(BUS_NAME));
    }

    /// As systemd does.
    fn stop(&mut self) {
        let mut service = self.service.take().unwrap();
        // SAFETY: a plain system call on a child that has not been collected.
        unsafe { libc::kill(service.0.id() as i32, libc::SIGTERM) };
        assert!(service.0.wait().unwrap().success());
    }

    fn has_owner(&self, name: &str) -> bool {
        zbus::block_on(async {
            let bus = zbus::fdo::DBusProxy::new(&self.bus).await.unwrap();
            bus.name_has_owner(name.try_into().unwrap()).await.unwrap()
        })
    }

    fn run(&self, arguments: &[&str]) -> Output {
        self.command(env!("CARGO_BIN_EXE_mindo")).args(arguments).output().unwrap()
    }

    /// Runs the command and returns the warnings.
    fn mindo(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        let errors = String::from_utf8(output.stderr).unwrap();
        assert!(output.status.success(), "mindo {arguments:?}: {errors}");
        errors
    }

    fn mindo_fails(&self, arguments: &[&str]) -> String {
        let output = self.run(arguments);
        assert!(!output.status.success(), "mindo {arguments:?} should fail");
        String::from_utf8(output.stderr).unwrap()
    }

    fn status(&self) -> Status {
        let output = self.run(&["status", "--json"]);
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).unwrap()
    }

    /// File names without the extension.
    fn names(&self) -> Vec<String> {
        let name = |path: &str| Path::new(path).file_stem().unwrap().to_str().unwrap().to_owned();
        self.status().wallpapers.iter().map(|wallpaper| name(&wallpaper.image)).collect()
    }

    fn extension(&self) -> Extension {
        Extension::new(&self.bus)
    }
}

/// What the extension does, without drawing.
struct Extension {
    bus: Connection,
    signals: Receiver<Vec<Row>>,
}

impl Extension {
    fn new(bus: &Connection) -> Self {
        let rule = format!("type='signal',interface='{SHELL_INTERFACE}',member='Wallpapers'");
        let mut stream =
            zbus::block_on(MessageStream::for_match_rule(rule.as_str(), bus, None)).unwrap();
        let (sender, signals) = mpsc::channel();
        thread::spawn(move || {
            while let Some(Ok(message)) = zbus::block_on(std::future::poll_fn(|context| {
                std::pin::Pin::new(&mut stream).poll_next(context)
            })) {
                let (rows,): (Vec<Row>,) = message.body().deserialize().unwrap();
                if sender.send(rows).is_err() {
                    break;
                }
            }
        });
        Self { bus: bus.clone(), signals }
    }

    fn call(&self, method: &str, body: &(impl serde::Serialize + zbus::DynamicType)) {
        zbus::block_on(self.bus.call_method(
            Some(BUS_NAME),
            OBJECT_PATH,
            Some(SHELL_INTERFACE),
            method,
            body,
        ))
        .unwrap();
    }

    fn set_layout(&self, workspaces: u32, monitors: &[Monitor]) -> Vec<Row> {
        self.call("SetLayout", &(workspaces, monitors));
        self.next()
    }

    fn next(&self) -> Vec<Row> {
        let rows = self.signals.recv_timeout(Duration::from_secs(10)).expect("no wallpapers");
        for (_, _, file) in &rows {
            assert!(Path::new(file).is_file(), "{file} is not ready");
        }
        rows
    }

    fn expect_silence(&self, time: Duration) {
        let rows = self.signals.recv_timeout(time);
        assert!(rows.is_err(), "unexpected {rows:?}");
    }
}

fn wait_for(what: &str, condition: impl Fn() -> bool) {
    let limit = Instant::now() + Duration::from_secs(12);
    while !condition() {
        assert!(Instant::now() < limit, "timeout waiting for {what}");
        thread::sleep(Duration::from_millis(50));
    }
}

fn distinct(rows: &[Row]) -> usize {
    let mut files: Vec<_> = rows.iter().map(|row| &row.2).collect();
    files.sort();
    files.dedup();
    files.len()
}

fn file_at<'a>(rows: &'a [Row], workspace: u32, monitor: &str) -> &'a str {
    &rows.iter().find(|row| row.0 == workspace && row.1 == monitor).unwrap().2
}

#[test]
fn every_mode_fills_every_workspace_and_monitor() {
    let mut session = Session::new(12);
    session.start();
    let extension = session.extension();
    let same_size = ("HDMI-1", "ACM", "Display", "A1", 320, 180);
    let rows = extension.set_layout(3, &[LAPTOP, same_size]);
    assert_eq!((rows.len(), distinct(&rows)), (6, 3));
    assert_eq!(file_at(&rows, 2, "eDP-1"), file_at(&rows, 2, "HDMI-1"));

    session.mindo(&["mode", "monitor"]);
    let rows = extension.next();
    assert_eq!((rows.len(), distinct(&rows)), (6, 2));
    session.mindo(&["mode", "combined"]);
    let rows = extension.next();
    assert_eq!((rows.len(), distinct(&rows)), (6, 6));
    let status = session.status();
    assert_eq!(status.mode, Mode::Combined);
    assert_eq!(status.display, Display::Extension);
    assert_eq!(status.wallpapers[3].workspace, Some(2));
    assert_eq!(status.wallpapers[3].monitor.as_deref(), Some("HDMI-1"));
    assert_eq!(status.warnings, [""; 0]);
}

#[test]
fn files_have_the_size_of_their_monitor() {
    let mut session = Session::new(6);
    session.start();
    let rows = session.extension().set_layout(1, &[LAPTOP, EXTERNAL]);
    for (monitor, size) in [("eDP-1", (320, 180)), ("HDMI-1", (400, 300))] {
        assert_eq!(image::image_dimensions(file_at(&rows, 1, monitor)).unwrap(), size);
    }
}

#[test]
fn next_previous_and_set() {
    let mut session = Session::new(9);
    session.start();
    let extension = session.extension();
    let first = extension.set_layout(2, &[LAPTOP]);
    assert_eq!(session.names(), ["01", "02"]);
    session.mindo(&["next"]);
    extension.next();
    assert_eq!(session.names(), ["03", "04"]);
    session.mindo(&["previous"]);
    assert_eq!(extension.next(), first);

    // A path relative to where the command runs, and outside the folders.
    let other = session.dir.path().join("other.png");
    fs::copy(session.pictures().join("09.png"), other).unwrap();
    let output = session
        .command(env!("CARGO_BIN_EXE_mindo"))
        .args(["set", "other.png", "--workspace", "2"])
        .current_dir(session.dir.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let rows = extension.next();
    assert_eq!(file_at(&rows, 1, "eDP-1"), file_at(&first, 1, "eDP-1"));
    assert_eq!(session.names(), ["01", "other"]);
    let image = session.pictures().join("05.png");
    session.mindo(&["set", image.to_str().unwrap()]);
    assert_eq!(distinct(&extension.next()), 1);
    assert_eq!(session.names(), ["05", "05"]);

    let image = image.to_str().unwrap();
    let error = session.mindo_fails(&["set", image, "--workspace", "3"]);
    assert!(error.contains("no workspace 3"), "{error}");
    let error = session.mindo_fails(&["set", image, "--monitor", "eDP-1"]);
    assert!(error.contains("every monitor"), "{error}");
    let error = session.mindo_fails(&["set", "/nonexistent.png"]);
    assert!(error.contains("not a file"), "{error}");
    let text = session.dir.path().join("text.png");
    fs::write(&text, "not an image").unwrap();
    let error = session.mindo_fails(&["set", text.to_str().unwrap()]);
    assert!(error.contains("cannot decode"), "{error}");
    assert_eq!(session.names(), ["05", "05"]);

    session.mindo(&["mode", "monitor"]);
    let error = session.mindo_fails(&["set", image, "--monitor", "DP-9"]);
    assert!(error.contains("no monitor \"DP-9\""), "{error}");
}

#[test]
fn changes_by_itself_unless_paused_or_locked() {
    let mut session = Session::new(9);
    session.start();
    let extension = session.extension();
    extension.set_layout(1, &[LAPTOP]);
    assert!(session.mindo_fails(&["interval", "4s"]).contains("minimum is 5s"));
    session.mindo(&["interval", "5s"]);
    let start = Instant::now();
    extension.next();
    let elapsed = start.elapsed().as_secs_f64();
    assert!((4.5..5.8).contains(&elapsed), "{elapsed}");

    session.mindo(&["pause"]);
    assert_eq!(session.status().next_change_seconds, None);
    extension.expect_silence(Duration::from_secs(6));
    session.mindo(&["toggle"]);
    assert!(!session.status().paused);
    extension.call("SetLocked", &(true,));
    extension.expect_silence(Duration::from_secs(6));
    extension.call("SetLocked", &(false,));
    extension.next();
}

#[test]
fn everything_survives_a_restart() {
    let mut session = Session::new(9);
    session.start();
    let extension = session.extension();
    extension.set_layout(2, &[LAPTOP, EXTERNAL]);
    session.mindo(&["mode", "combined"]);
    extension.next();
    session.mindo(&["next"]);
    let before = extension.next();
    session.mindo(&["interval", "2h"]);
    session.mindo(&["pause"]);
    session.stop();

    session.start();
    assert_eq!(extension.set_layout(2, &[LAPTOP, EXTERNAL]), before);
    let status = session.status();
    assert!(status.paused);
    assert_eq!(status.mode, Mode::Combined);
    assert_eq!(status.interval.to_string(), "2h");
}

#[test]
fn monitors_and_workspaces_come_and_go() {
    let mut session = Session::new(12);
    session.write_config(&format!(
        "mode = \"combined\"\norder = \"sequential\"\nfolders = [{:?}]",
        session.pictures()
    ));
    session.start();
    let extension = session.extension();
    let one = extension.set_layout(2, &[LAPTOP]);
    let two = extension.set_layout(2, &[EXTERNAL, LAPTOP]);
    assert_eq!(distinct(&two), 4, "a new monitor must not repeat wallpapers");
    for workspace in [1, 2] {
        assert_eq!(file_at(&one, workspace, "eDP-1"), file_at(&two, workspace, "eDP-1"));
    }
    extension.set_layout(2, &[LAPTOP]);
    assert_eq!(extension.set_layout(2, &[LAPTOP, EXTERNAL]).len(), 4);
    let three = extension.set_layout(3, &[LAPTOP, EXTERNAL]);
    assert_eq!(distinct(&three), 6);
    assert_eq!(file_at(&three, 2, "HDMI-1"), file_at(&two, 2, "HDMI-1"));
}

#[test]
fn notices_changes_in_the_folders() {
    let mut session = Session::new(2);
    session.start();
    let extension = session.extension();
    extension.set_layout(2, &[LAPTOP]);

    // Also inside a folder created later.
    fs::create_dir(session.pictures().join("new")).unwrap();
    thread::sleep(Duration::from_secs(3));
    session.add_image("new/03.png");
    wait_for("the new image", || session.status().images == 3);
    fs::remove_file(session.pictures().join("01.png")).unwrap();
    extension.next();
    assert_eq!(session.names(), ["03", "02"]);

    // All gone, as with an unmounted disk: keep what is shown.
    let aside = session.dir.path().join("aside");
    fs::rename(session.pictures(), &aside).unwrap();
    wait_for("the folder to go", || session.status().images == 0);
    assert!(session.mindo_fails(&["next"]).contains("no images"));
    assert_eq!(session.names(), ["03", "02"]);
    fs::rename(&aside, session.pictures()).unwrap();
    session.mindo(&["next"]);
    assert_eq!(session.status().images, 2);
}

#[test]
fn damaged_images_are_replaced() {
    let mut session = Session::new(4);
    fs::write(session.pictures().join("01.png"), "not an image").unwrap();
    fs::write(session.pictures().join("04.png"), "not an image").unwrap();
    session.start();
    let extension = session.extension();
    extension.set_layout(2, &[LAPTOP]);
    assert_eq!(session.names(), ["03", "02"]);
    wait_for("the next image to be checked", || session.status().images == 2);
    let warnings = session.status().warnings;
    assert_eq!(warnings.len(), 2, "{warnings:?}");

    // Repaired.
    session.add_image("01.png");
    wait_for("the repaired image", || session.status().images == 3);
}

#[test]
fn folders_are_managed_from_the_command_line() {
    let mut session = Session::new(3);
    session.write_config("");
    session.start();
    let extension = session.extension();
    extension.call("SetLayout", &(1u32, &[LAPTOP][..]));
    assert!(session.mindo(&["pause"]).contains("folder add"));
    let pictures = session.pictures().display().to_string();
    assert!(session.mindo_fails(&["folder", "add", "/nonexistent"]).contains("cannot read"));
    session.mindo(&["folder", "add", &pictures]);
    extension.next();
    session.mindo(&["folder", "add", &format!("{pictures}/")]);
    let list = session.run(&["folder", "list"]).stdout;
    assert_eq!(String::from_utf8(list).unwrap(), format!("{pictures}\n"));
    session.mindo(&["folder", "remove", &pictures]);
    assert!(session.mindo_fails(&["folder", "remove", &pictures]).contains("not in the list"));
}

#[test]
fn at_most_five_folders() {
    let mut session = Session::new(3);
    let folders: Vec<String> = (1..=7)
        .map(|i| {
            let folder = session.dir.path().join(format!("folder-{i}"));
            fs::create_dir(&folder).unwrap();
            fs::copy(session.pictures().join("01.png"), folder.join(format!("{i}1.png"))).unwrap();
            folder.display().to_string()
        })
        .collect();
    session.write_config("order = \"sequential\"");
    session.start();
    // No wallpapers arrive until there is a folder.
    session.extension().call("SetLayout", &(2u32, &[LAPTOP][..]));
    for folder in &folders[..4] {
        session.mindo(&["folder", "add", folder]);
    }
    session.mindo(&["place", "folder", &folders[4], "--workspace", "2"]);
    for arguments in
        [&["folder", "add", &folders[5]][..], &["place", "folder", &folders[5], "--workspace", "1"]]
    {
        let error = session.mindo_fails(arguments);
        assert!(error.contains("5 folders at most"), "{error}");
    }
    let status = session.status();
    assert_eq!((status.folders.len(), status.folders_read, status.images), (4, 5, 4));
    assert!(status.wallpapers[0].source.is_none());
    // A folder inside another is part of it.
    fs::create_dir(Path::new(&folders[0]).join("inside")).unwrap();
    session.mindo(&["folder", "add", &format!("{}/inside", folders[0])]);
    session.stop();

    // A file with more works with the first ones, and tells.
    session.write_config(&format!("folders = {folders:?}\nfavorites = [\"/old.png\"]"));
    session.start();
    let status = session.status();
    assert_eq!((status.folders.len(), status.folders_read, status.images), (7, 5, 5));
    let warning = status.warnings.iter().find(|w| w.contains("5 folders at most")).unwrap();
    assert!(warning.contains(&folders[5]) && warning.contains(&folders[6]), "{warning}");
    session.mindo(&["interval", "30s"]);
    session.mindo(&["folder", "remove", &folders[0]]);
    session.mindo(&["folder", "remove", &folders[1]]);
    let status = session.status();
    assert_eq!((status.folders.len(), status.folders_read, status.images), (5, 5, 5));
    assert!(!status.warnings.iter().any(|w| w.contains("at most")));
}

#[test]
fn damaged_files_do_not_stop_the_service() {
    let mut session = Session::new(3);
    fs::create_dir_all(session.state_file().parent().unwrap()).unwrap();
    fs::write(session.state_file(), "{ damaged").unwrap();
    session.start();
    let extension = session.extension();
    extension.set_layout(1, &[LAPTOP]);
    let aside = session.state_file().with_extension("json.damaged");
    assert_eq!(fs::read_to_string(aside).unwrap(), "{ damaged");
    session.stop();

    // The configuration belongs to the user: it is never overwritten.
    session.write_config("mode = \"tiles\"");
    session.start();
    assert!(session.status().warnings[0].contains("tiles"));
    assert!(session.mindo_fails(&["mode", "monitor"]).contains("tiles"));
}

#[test]
fn the_state_of_a_stopped_service_does_not_start_it() {
    let session = Session::new(0);
    assert!(session.mindo_fails(&["status"]).contains("not running"));
}

#[test]
fn places_have_their_own_images_and_remember_them() {
    let mut session = Session::new(9);
    let apart = session.dir.path().join("apart");
    fs::create_dir(&apart).unwrap();
    for (name, from) in [("a.png", "08.png"), ("b.png", "09.png")] {
        fs::copy(session.pictures().join(from), apart.join(name)).unwrap();
    }
    let (apart, fixed) = (apart.to_str().unwrap().to_owned(), session.pictures().join("07.png"));
    let fixed = fixed.to_str().unwrap();
    session.start();
    let extension = session.extension();
    extension.set_layout(3, &[LAPTOP]);

    session.mindo(&["place", "image", fixed, "--workspace", "1"]);
    extension.next();
    session.mindo(&["place", "folder", &apart, "--workspace", "2"]);
    extension.next();
    assert_eq!(session.names(), ["07", "a", "03"]);
    session.mindo(&["next"]);
    extension.next();
    assert_eq!(session.names(), ["07", "b", "04"]);
    let wallpapers = session.status().wallpapers;
    assert_eq!(wallpapers[0].source, Some(Source::Image(fixed.into())));
    assert_eq!(wallpapers[1].source, Some(Source::Folder((&apart).into())));
    assert_eq!((session.status().images, &wallpapers[2].source), (9, &None));

    // A wallpaper chosen in the picker does not undo it.
    let other = session.pictures().join("05.png");
    session.mindo(&["set", other.to_str().unwrap(), "--workspace", "1"]);
    extension.next();
    assert_eq!(session.names()[0], "05");
    session.mindo(&["next"]);
    extension.next();
    let before = session.names();
    assert_eq!(before[0], "07");
    session.stop();
    session.start();
    extension.set_layout(3, &[LAPTOP]);
    assert_eq!(session.names(), before);

    // Also the images that arrive later.
    fs::copy(fixed, Path::new(&apart).join("c.png")).unwrap();
    thread::sleep(Duration::from_secs(3));
    session.mindo(&["next"]);
    session.mindo(&["next"]);
    assert_eq!(session.names()[1], "c");

    session.mindo(&["place", "general"]);
    session.mindo(&["next"]);
    assert!(session.status().wallpapers.iter().all(|wallpaper| wallpaper.source.is_none()));

    let empty = session.dir.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let error = session.mindo_fails(&["place", "folder", empty.to_str().unwrap()]);
    assert!(error.contains("no images"), "{error}");
    assert!(session.mindo_fails(&["place", "folder", "/nonexistent"]).contains("cannot use"));
    let error = session.mindo_fails(&["place", "general", "--workspace", "9"]);
    assert!(error.contains("no workspace 9"), "{error}");
}

#[test]
fn recent_images() {
    let mut session = Session::new(9);
    session.start();
    let extension = session.extension();
    extension.set_layout(2, &[LAPTOP]);
    let path = |name: &str| session.pictures().join(name).display().to_string();
    for name in ["06.png", "08.png"] {
        session.mindo(&["set", &path(name), "--workspace", "2"]);
        extension.next();
    }
    let recent = session.status().recent;
    assert_eq!(recent, ["08.png", "06.png", "01.png", "02.png"].map(path));
}

#[test]
fn tells_when_the_status_changes() {
    let mut session = Session::new(9);
    session.start();
    let rule = format!("type='signal',interface='{CONTROL_INTERFACE}',member='Changed'");
    let mut stream =
        zbus::block_on(MessageStream::for_match_rule(rule.as_str(), &session.bus, None)).unwrap();
    let (sender, signals) = mpsc::channel();
    thread::spawn(move || {
        while let Some(Ok(_)) = zbus::block_on(std::future::poll_fn(|context| {
            std::pin::Pin::new(&mut stream).poll_next(context)
        })) {
            if sender.send(()).is_err() {
                break;
            }
        }
    });
    let short = Duration::from_secs(1);
    let drain = || while signals.recv_timeout(short).is_ok() {};
    session.extension().set_layout(1, &[LAPTOP]);
    drain();
    session.mindo(&["pause"]);
    assert!(signals.recv_timeout(short).is_ok());
    drain();
    // Otherwise whoever asks when it changes would never stop asking.
    session.status();
    assert!(signals.recv_timeout(short).is_err());
}

struct Variety;

#[interface(name = "com.peterlevi.Variety")]
impl Variety {}

#[test]
fn warns_about_variety() {
    let mut session = Session::new(3);
    session.start();
    session.extension().set_layout(1, &[LAPTOP]);
    assert!(!session.mindo(&["next"]).contains("Variety"));
    let variety = zbus::block_on(
        connection::Builder::address(session.address.as_str())
            .serve_at("/com/peterlevi/Variety", Variety)
            .name("com.peterlevi.Variety")
            .build(),
    )
    .unwrap();
    wait_for("the warning", || session.mindo(&["next"]).contains("Variety"));
    drop(variety);
    wait_for("no warning", || session.status().warnings.is_empty());
}

// --- Without the extension ---

struct DisplayConfig;

type Properties = HashMap<String, OwnedVariant>;
type Id = (String, String, String, String);

#[interface(name = "org.gnome.Mutter.DisplayConfig")]
impl DisplayConfig {
    #[allow(clippy::type_complexity)]
    fn get_current_state(
        &self,
    ) -> (
        u32,
        Vec<(Id, Vec<(String, i32, i32, f64, f64, Vec<f64>, Properties)>, Properties)>,
        Vec<(i32, i32, f64, u32, bool, Vec<Id>, Properties)>,
        Properties,
    ) {
        let id = |monitor: Monitor| {
            (monitor.0.into(), monitor.1.into(), monitor.2.into(), monitor.3.into())
        };
        let mode = |monitor: Monitor| {
            let current = HashMap::from([("is-current".to_owned(), true.into())]);
            let size = (monitor.4 as i32, monitor.5 as i32);
            ("mode".into(), size.0, size.1, 60.0, 1.0, vec![1.0], current)
        };
        let monitors = [LAPTOP, EXTERNAL].map(|m| (id(m), vec![mode(m)], HashMap::new()));
        let logical = vec![
            (0, 0, 1.0, 0, true, vec![id(LAPTOP)], HashMap::new()),
            (320, 0, 1.0, 0, false, vec![id(EXTERNAL)], HashMap::new()),
        ];
        (1, monitors.into(), logical, HashMap::new())
    }
}

#[test]
fn monitor_mode_works_without_the_extension() {
    let mut session = Session::new(6);
    let folder = session.pictures();
    session.write_config(&format!("mode = \"monitor\"\nfolders = [{folder:?}]"));
    let _gnome = zbus::block_on(
        connection::Builder::address(session.address.as_str())
            .serve_at("/org/gnome/Mutter/DisplayConfig", DisplayConfig)
            .name("org.gnome.Mutter.DisplayConfig")
            .build(),
    )
    .unwrap();
    let schema = "org.gnome.desktop.background";
    let get = |session: &Session, key: &str| {
        let output = session.command("gsettings").args(["get", schema, key]).output().unwrap();
        String::from_utf8(output.stdout).unwrap().trim().trim_matches('\'').to_owned()
    };
    let set = |session: &Session, key: &str, value: &str| {
        let mut command = session.command("gsettings");
        assert!(command.args(["set", schema, key, value]).status().unwrap().success());
    };
    set(&session, "picture-uri", "file:///mine.jpg");
    set(&session, "picture-uri-dark", "file:///mine-dark.jpg");
    set(&session, "picture-options", "scaled");
    let is_original = |session: &Session| {
        get(session, "picture-uri") == "file:///mine.jpg"
            && get(session, "picture-uri-dark") == "file:///mine-dark.jpg"
            && get(session, "picture-options") == "scaled"
    };

    session.start();
    wait_for("the spanned image", || get(&session, "picture-options") == "spanned");
    let first = get(&session, "picture-uri");
    let size = image::image_dimensions(first.strip_prefix("file://").unwrap()).unwrap();
    assert_eq!(size, (720, 300));
    assert_eq!(session.status().display, Display::Spanned);
    session.mindo(&["next"]);
    wait_for("another image", || get(&session, "picture-uri") != first);

    // A normal stop, and a crash.
    session.stop();
    assert!(is_original(&session));
    session.start();
    wait_for("the spanned image", || get(&session, "picture-options") == "spanned");
    session.service = None;
    assert!(!is_original(&session));

    // The extension takes over.
    session.start();
    session.extension().set_layout(2, &[LAPTOP, EXTERNAL]);
    wait_for("the original", || is_original(&session));
    assert_eq!(session.status().display, Display::Extension);

    // Other modes need it.
    session.extension().call("Release", &());
    wait_for("the spanned image", || get(&session, "picture-options") == "spanned");
    assert!(session.mindo(&["mode", "workspace"]).contains("only monitor mode"));
    assert!(is_original(&session));

    // What the user chooses meanwhile wins.
    session.mindo(&["mode", "monitor"]);
    wait_for("the spanned image", || get(&session, "picture-options") == "spanned");
    set(&session, "picture-uri", "file:///chosen.jpg");
    session.stop();
    assert_eq!(get(&session, "picture-uri"), "file:///chosen.jpg");
}
