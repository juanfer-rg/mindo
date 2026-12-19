use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

use mindo_core::{Engine, Library, Mode, MonitorInfo, Order, Slot, Source, State, Target};
use tempfile::TempDir;

/// A folder with empty files called 01.jpg, 02.jpg…
fn library(count: usize) -> (TempDir, Library) {
    let dir = tempfile::tempdir().unwrap();
    for number in 1..=count {
        fs::write(dir.path().join(format!("{number:02}.jpg")), "").unwrap();
    }
    let library = Library::scan(&[dir.path().into()]);
    assert_eq!(library.images().len(), count);
    (dir, library)
}

fn monitor(connector: &str, product: &str, serial: &str, size: (u32, u32)) -> MonitorInfo {
    MonitorInfo {
        connector: connector.into(),
        vendor: "ACM".into(),
        product: product.into(),
        serial: serial.into(),
        width: size.0,
        height: size.1,
    }
}

fn laptop() -> MonitorInfo {
    monitor("eDP-1", "Panel", "0x00000000", (1920, 1080))
}

fn external() -> MonitorInfo {
    monitor("DP-1", "Display", "A1", (2560, 1440))
}

fn engine(mode: Mode, order: Order, workspaces: u32, library: &Library) -> Engine {
    let mut engine = Engine::new(mode, order, State::default());
    engine.set_layout(workspaces, &[laptop(), external()], library);
    engine
}

fn shown(engine: &Engine) -> Vec<(Slot, PathBuf)> {
    engine.wallpapers().into_iter().map(|(slot, image)| (slot.clone(), image.into())).collect()
}

/// File names without the extension, in slot order.
fn names(engine: &Engine) -> Vec<String> {
    let name = |image: &Path| image.file_stem().unwrap().to_str().unwrap().to_owned();
    engine.wallpapers().into_iter().map(|(_, image)| name(image)).collect()
}

fn assert_distinct(engine: &Engine) {
    let names = names(engine);
    assert_eq!(names.iter().collect::<HashSet<_>>().len(), names.len(), "{names:?}");
}

#[test]
fn each_mode_has_its_number_of_wallpapers() {
    let (_dir, library) = library(20);
    for (mode, count) in [(Mode::Workspace, 3), (Mode::Monitor, 2), (Mode::Combined, 6)] {
        for order in [Order::Random, Order::Sequential] {
            let engine = engine(mode, order, 3, &library);
            assert_eq!(names(&engine).len(), count);
            assert_distinct(&engine);
        }
    }
}

#[test]
fn each_mode_keeps_its_own_assignments() {
    let (_dir, library) = library(30);
    let mut engine = engine(Mode::Workspace, Order::Random, 3, &library);
    let workspace = shown(&engine);
    engine.set_mode(Mode::Combined, &library);
    let combined = shown(&engine);
    engine.set_mode(Mode::Monitor, &library);
    engine.next(&library);
    let monitor = shown(&engine);

    engine.set_mode(Mode::Workspace, &library);
    assert_eq!(shown(&engine), workspace);
    engine.set_mode(Mode::Combined, &library);
    assert_eq!(shown(&engine), combined);
    engine.set_mode(Mode::Monitor, &library);
    assert_eq!(shown(&engine), monitor);
}

#[test]
fn sequential_order_goes_both_ways() {
    let (_dir, library) = library(7);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 3, &library);
    assert_eq!(names(&engine), ["01", "02", "03"]);
    engine.next(&library);
    assert_eq!(names(&engine), ["04", "05", "06"]);
    engine.next(&library);
    assert_eq!(names(&engine), ["07", "01", "02"]);
    engine.previous(&library);
    assert_eq!(names(&engine), ["04", "05", "06"]);
    engine.previous(&library);
    assert_eq!(names(&engine), ["01", "02", "03"]);
    engine.next(&library);
    engine.next(&library);
    assert_eq!(names(&engine), ["07", "01", "02"]);
    engine.next(&library);
    assert_eq!(names(&engine), ["03", "04", "05"]);
}

#[test]
fn previous_works_after_a_restart() {
    let (_dir, library) = library(12);
    for order in [Order::Sequential, Order::Random] {
        let mut engine = engine(Mode::Workspace, order, 3, &library);
        let first = shown(&engine);
        engine.next(&library);
        let second = shown(&engine);

        let mut engine = Engine::new(Mode::Workspace, order, engine.state().clone());
        engine.set_layout(3, &[laptop(), external()], &library);
        assert_eq!(shown(&engine), second);
        engine.previous(&library);
        assert_eq!(shown(&engine), first);
        engine.next(&library);
        assert_eq!(shown(&engine), second);
    }
}

#[test]
fn random_order_shows_everything_before_repeating() {
    let (_dir, library) = library(60);
    let mut engine = engine(Mode::Combined, Order::Random, 3, &library);
    let mut seen: HashSet<_> = names(&engine).into_iter().collect();
    for _ in 1..10 {
        engine.next(&library);
        assert_distinct(&engine);
        seen.extend(names(&engine));
    }
    assert_eq!(seen.len(), 60);
    // The second round has another order, and still no repeated images.
    for _ in 0..50 {
        let before: HashSet<_> = names(&engine).into_iter().collect();
        engine.next(&library);
        assert_distinct(&engine);
        assert!(names(&engine).iter().all(|name| !before.contains(name)));
    }
}

#[test]
fn few_images_still_work() {
    for order in [Order::Random, Order::Sequential] {
        for count in 0..=7 {
            let (_dir, library) = library(count);
            let mut engine = engine(Mode::Combined, order, 3, &library);
            for _ in 0..20 {
                let expected = if count == 0 { 0 } else { 6 };
                assert_eq!(names(&engine).len(), expected);
                let distinct = names(&engine).into_iter().collect::<HashSet<_>>().len();
                assert_eq!(distinct, count.min(6));
                assert_eq!(engine.next(&library), count > 0);
            }
            assert_eq!(engine.previous(&library), count > 0);
        }
    }
}

#[test]
fn upcoming_is_what_next_shows() {
    let (_dir, library) = library(8);
    let mut engine = engine(Mode::Workspace, Order::Random, 3, &library);
    // Enough changes to shuffle several times.
    for _ in 0..20 {
        let upcoming = engine.upcoming(&library);
        assert_eq!(engine.upcoming(&library), upcoming);
        engine.next(&library);
        assert_eq!(shown(&engine), upcoming);
    }
}

#[test]
fn workspaces_come_and_go() {
    let (_dir, library) = library(40);
    for mode in [Mode::Workspace, Mode::Combined] {
        let monitors = [laptop(), external()];
        let mut engine = engine(mode, Order::Random, 3, &library);
        let three = shown(&engine);

        engine.set_layout(4, &monitors, &library);
        assert_distinct(&engine);
        assert_eq!(shown(&engine)[..three.len()], three);
        let four = shown(&engine);

        engine.set_layout(2, &monitors, &library);
        let per_workspace = three.len() / 3;
        assert_eq!(shown(&engine), three[..2 * per_workspace]);

        // The position remembers its wallpaper.
        engine.set_layout(4, &monitors, &library);
        assert_eq!(shown(&engine), four);
    }
}

#[test]
fn a_slot_that_returns_does_not_repeat_a_visible_image() {
    let (_dir, library) = library(6);
    let monitors = [laptop()];
    let mut engine = Engine::new(Mode::Workspace, Order::Sequential, State::default());
    engine.set_layout(3, &monitors, &library);
    assert_eq!(names(&engine), ["01", "02", "03"]);
    engine.set_layout(2, &monitors, &library);
    for _ in 0..3 {
        engine.next(&library);
    }
    // 03, remembered by workspace 3, is now on display in another one.
    assert_eq!(names(&engine), ["02", "03"]);
    let before = names(&engine);
    engine.set_layout(3, &monitors, &library);
    assert_eq!(names(&engine)[..2], before);
    assert_distinct(&engine);
}

/// The prototype renumbered the slots here and repeated wallpapers.
#[test]
fn monitors_come_and_go() {
    let (_dir, library) = library(40);
    let only = |engine: &Engine, product: &str| -> Vec<_> {
        let belongs = |slot: &Slot| slot.monitor().unwrap().as_str().contains(product);
        shown(engine).into_iter().filter(|(slot, _)| belongs(slot)).collect()
    };
    for mode in [Mode::Monitor, Mode::Combined] {
        let mut engine = Engine::new(mode, Order::Random, State::default());
        engine.set_layout(3, &[laptop()], &library);
        let alone = shown(&engine);

        // The new one is listed first, and moves every position.
        engine.set_layout(3, &[external(), laptop()], &library);
        assert_distinct(&engine);
        assert_eq!(only(&engine, "Panel"), alone);
        let on_external = only(&engine, "Display");

        engine.set_layout(3, &[laptop()], &library);
        assert_eq!(shown(&engine), alone);

        // It is the same monitor on another connector.
        let moved = MonitorInfo { connector: "HDMI-1".into(), ..external() };
        engine.set_layout(3, &[laptop(), moved], &library);
        assert_eq!(only(&engine, "Display"), on_external);
        assert_eq!(only(&engine, "Panel"), alone);
    }
}

/// The two states that Mutter reported on a real laptop, before and after
/// connecting a television.
#[test]
fn real_laptop_and_television() {
    let (_dir, library) = library(20);
    let real = |connector: &str, vendor: &str, product: &str, serial: &str| MonitorInfo {
        connector: connector.into(),
        vendor: vendor.into(),
        product: product.into(),
        serial: serial.into(),
        width: 1920,
        height: 1080,
    };
    let panel = real("eDP-1", "AUO", "0x408d", "0x00000000");
    let television = real("HDMI-1", "GSM", "LG TV", "0x01010101");

    let mut engine = Engine::new(Mode::Combined, Order::Random, State::default());
    engine.set_layout(3, std::slice::from_ref(&panel), &library);
    let alone = shown(&engine);
    engine.set_layout(3, &[panel, television], &library);
    assert_eq!(engine.monitor_at("eDP-1").unwrap().as_str(), "AUO:0x408d@eDP-1");
    assert_eq!(engine.monitor_at("HDMI-1").unwrap().as_str(), "GSM:LG TV@HDMI-1");
    assert_eq!(names(&engine).len(), 6);
    assert_distinct(&engine);
    assert!(alone.iter().all(|kept| shown(&engine).contains(kept)));

    // Both have the same size, so one file serves the two of them.
    let full_hd = Target::Wallpaper { width: 1920, height: 1080 };
    assert_eq!(engine.targets(&Slot::Workspace { workspace: 1 }), [full_hd]);
}

#[test]
fn a_twin_monitor_does_not_take_the_wallpaper_of_the_first() {
    let (_dir, library) = library(20);
    let first = external();
    let twin = MonitorInfo { connector: "DP-2".into(), ..external() };
    let mut engine = Engine::new(Mode::Monitor, Order::Random, State::default());
    engine.set_layout(1, std::slice::from_ref(&first), &library);
    let before = names(&engine);

    engine.set_layout(1, &[twin.clone(), first.clone()], &library);
    let both = names(&engine);
    assert_eq!(both[1], before[0]);
    assert_distinct(&engine);

    engine.set_layout(1, &[twin], &library);
    assert_eq!(names(&engine), both[..1]);
    engine.set_layout(1, &[first], &library);
    assert_eq!(names(&engine), both[1..]);
}

#[test]
fn targets_follow_the_monitors_of_the_slot() {
    let (_dir, library) = library(9);
    let engine = engine(Mode::Workspace, Order::Random, 2, &library);
    let small = Target::Wallpaper { width: 1920, height: 1080 };
    let large = Target::Wallpaper { width: 2560, height: 1440 };
    assert_eq!(engine.targets(&Slot::Workspace { workspace: 1 }), [small, large]);
    let monitor = engine.monitor_at("DP-1").unwrap().clone();
    assert_eq!(engine.targets(&Slot::Combined { workspace: 1, monitor }), [large]);
}

#[test]
fn a_chosen_image_stays_until_the_next_change() {
    let (dir, library) = library(20);
    let outside = tempfile::tempdir().unwrap();
    let chosen = outside.path().join("chosen.jpg");
    fs::write(&chosen, "").unwrap();

    let mut engine = engine(Mode::Workspace, Order::Random, 2, &library);
    let original = names(&engine);
    let slot = Slot::Workspace { workspace: 2 };
    engine.set(&slot, &chosen).unwrap();
    assert_eq!(names(&engine)[1], "chosen");
    engine.refresh(&library);
    engine.set_layout(3, &[laptop()], &library);
    assert_eq!(names(&engine)[1], "chosen");

    engine.next(&library);
    assert!(!names(&engine).contains(&"chosen".into()));
    engine.previous(&library);
    assert_eq!(names(&engine)[1], "chosen");
    engine.previous(&library);
    assert_eq!(names(&engine)[1], original[1]);

    assert!(engine.set(&Slot::Workspace { workspace: 9 }, &chosen).is_err());
    assert!(engine.set(&slot, &dir.path().join("missing.jpg")).is_err());
    assert!(engine.set(&slot, Path::new("relative.jpg")).is_err());
}

#[test]
fn removed_images_are_replaced_but_an_empty_library_changes_nothing() {
    let (_dir, mut library) = library(20);
    let mut engine = engine(Mode::Workspace, Order::Random, 3, &library);
    let before = shown(&engine);

    // For example, the disk with the images is not mounted.
    engine.refresh(&Library::default());
    assert!(!engine.next(&Library::default()));
    assert_eq!(shown(&engine), before);

    library.remove(&before[1].1);
    engine.refresh(&library);
    let after = shown(&engine);
    assert_eq!((&after[0], &after[2]), (&before[0], &before[2]));
    assert_ne!(after[1], before[1]);
    assert_distinct(&engine);
}

#[test]
fn a_chosen_image_repeated_on_display_survives_a_restart() {
    let (_dir, library) = library(30);
    let mut engine = engine(Mode::Monitor, Order::Random, 3, &library);
    let [laptop_slot, external_slot] = [laptop(), external()]
        .map(|info| Slot::Monitor { monitor: engine.monitor_at(&info.connector).unwrap().clone() });
    let laptop_image = shown(&engine).into_iter().find(|(slot, _)| *slot == laptop_slot).unwrap().1;
    engine.set(&external_slot, &laptop_image).unwrap();
    let before = shown(&engine);
    assert!(before.iter().all(|(_, image)| *image == laptop_image));

    let mut restored = Engine::new(Mode::Monitor, Order::Random, engine.state().clone());
    restored.set_layout(3, &[laptop(), external()], &library);
    assert_eq!(shown(&restored), before);
}

#[test]
fn state_survives_on_disk() {
    let (dir, library) = library(30);
    let path = dir.path().join("state/state.json");
    assert_eq!(State::load(&path).unwrap(), State::default());

    let mut engine = engine(Mode::Workspace, Order::Random, 3, &library);
    engine.set_mode(Mode::Combined, &library);
    engine.set_mode(Mode::Monitor, &library);
    engine
        .set(
            &Slot::Monitor { monitor: engine.monitor_at("DP-1").unwrap().clone() },
            &library.images()[0],
        )
        .unwrap();
    engine.set_paused(true);
    engine.state().save(&path).unwrap();

    let state = State::load(&path).unwrap();
    assert_eq!(&state, engine.state());
    assert!(state.paused);
    let mut restored = Engine::new(Mode::Monitor, Order::Random, state);
    restored.set_layout(3, &[laptop(), external()], &library);
    assert_eq!(shown(&restored), shown(&engine));
    for mode in Mode::ALL {
        restored.set_mode(mode, &library);
        engine.set_mode(mode, &library);
        assert_eq!(shown(&restored), shown(&engine));
    }

    let text = fs::read_to_string(&path).unwrap();
    fs::write(&path, &text[..text.len() / 2]).unwrap();
    let error = State::load(&path).unwrap_err().to_string();
    assert!(error.contains("state.json is damaged"), "{error}");
}

#[test]
fn placements_cover_every_workspace_and_monitor_in_every_mode() {
    let (_dir, library) = library(20);
    for (mode, distinct) in [(Mode::Workspace, 3), (Mode::Monitor, 2), (Mode::Combined, 6)] {
        let engine = engine(mode, Order::Random, 3, &library);
        let placements = engine.placements();
        let places: Vec<_> =
            placements.iter().map(|p| (p.workspace, p.connector.as_str())).collect();
        let expected: Vec<_> = (1..=3).flat_map(|w| [(w, "eDP-1"), (w, "DP-1")]).collect();
        assert_eq!(places, expected);
        assert_eq!(placements.iter().map(|p| &p.image).collect::<HashSet<_>>().len(), distinct);
        for place in placements {
            let (width, height) =
                if place.connector == "eDP-1" { (1920, 1080) } else { (2560, 1440) };
            assert_eq!(place.target, Target::Wallpaper { width, height });
        }
    }
}

#[test]
fn a_forgotten_image_is_replaced_even_if_the_user_chose_it() {
    let (dir, library) = library(10);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 2, &library);
    let chosen = dir.path().join("09.jpg");
    let slot = engine.slots()[0].clone();
    engine.set(&slot, &chosen).unwrap();
    let mut library = library.clone();
    library.remove(&chosen);
    engine.refresh(&library);
    assert_eq!(names(&engine)[0], "09", "the file still exists");

    engine.forget(&chosen);
    engine.refresh(&library);
    assert!(!names(&engine).contains(&"09".into()));
    assert_distinct(&engine);
}

// --- Sources ---

fn file(dir: &Path, name: &str) -> PathBuf {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, "").unwrap();
    path
}

/// 20 general images, 3 in another folder and another one apart.
struct Sources {
    general: TempDir,
    other: TempDir,
    apart: PathBuf,
}

impl Sources {
    fn new() -> Self {
        let (general, _) = library(20);
        let other = tempfile::tempdir().unwrap();
        for name in ["a/x.jpg", "a/y.jpg", "a/z.jpg"] {
            file(other.path(), name);
        }
        let apart = file(other.path(), "apart.jpg");
        Self { general, other, apart }
    }

    fn folder(&self) -> Source {
        Source::Folder(self.other.path().join("a"))
    }

    fn library(&self, sources: &BTreeMap<Slot, Source>) -> Library {
        Library::scan_with(&[self.general.path().into()], sources.values())
    }
}

fn workspace(workspace: u32) -> Slot {
    Slot::Workspace { workspace }
}

#[test]
fn a_fixed_image_stays_while_the_others_change() {
    let files = Sources::new();
    let fixed = files.other.path().join("a/x.jpg");
    let sources = BTreeMap::from([(workspace(2), Source::Image(fixed.clone()))]);
    let library = files.library(&sources);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 3, &library);
    engine.set_sources(sources, &library);
    assert_eq!(names(&engine), ["01", "x", "03"]);
    engine.next(&library);
    // Without skipping any of the general images.
    assert_eq!(names(&engine), ["04", "x", "05"]);
    assert_eq!(engine.upcoming(&library)[1].1, fixed);
    engine.previous(&library);
    assert_eq!(names(&engine), ["01", "x", "03"]);

    // An image from the picker only lasts until the next change.
    engine.set(&workspace(2), &files.apart).unwrap();
    assert_eq!(names(&engine), ["01", "apart", "03"]);
    engine.next(&library);
    assert_eq!(names(&engine)[1], "x");

    // Free again: it changes with the rest.
    engine.set_sources(BTreeMap::new(), &files.library(&BTreeMap::new()));
    engine.next(&library);
    assert_ne!(names(&engine)[1], "x");
}

#[test]
fn a_folder_only_feeds_its_slot_and_keeps_its_position() {
    let files = Sources::new();
    let sources = BTreeMap::from([(workspace(1), files.folder())]);
    let library = files.library(&sources);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 2, &library);
    engine.set_sources(sources.clone(), &library);
    assert_eq!(names(&engine), ["x", "02"]);
    for expected in [["y", "03"], ["z", "04"]] {
        engine.next(&library);
        assert_eq!(names(&engine), expected);
    }

    let text = serde_json::to_string(engine.state()).unwrap();
    let state: State = serde_json::from_str(&text).unwrap();
    let mut again = Engine::new(Mode::Workspace, Order::Sequential, state);
    again.set_sources(sources, &library);
    again.set_layout(2, &[laptop()], &library);
    assert_eq!(names(&again), ["z", "04"]);
    again.next(&library);
    assert_eq!(names(&again), ["x", "05"]);
}

#[test]
fn a_source_without_images_uses_the_general_folders() {
    let files = Sources::new();
    let folder = tempfile::tempdir().unwrap();
    let only = file(folder.path(), "only.jpg");
    let sources = BTreeMap::from([(workspace(1), Source::Folder(folder.path().into()))]);
    let mut library = files.library(&sources);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 2, &library);
    engine.set_sources(sources.clone(), &library);
    assert_eq!(names(&engine)[0], "only");

    // Damaged: nothing tries to show it again.
    library.remove(&only);
    engine.forget(&only);
    engine.refresh(&library);
    assert_eq!(names(&engine), ["03", "02"]);
    file(folder.path(), "new.jpg");
    fs::remove_file(&only).unwrap();
    let library = files.library(&sources);
    engine.refresh(&library);
    engine.next(&library);
    assert_eq!(names(&engine)[0], "new");
}

#[test]
fn each_mode_has_its_own_sources() {
    let files = Sources::new();
    let sources = BTreeMap::from([(workspace(1), files.folder())]);
    let library = files.library(&sources);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 2, &library);
    engine.set_sources(sources, &library);
    engine.set_mode(Mode::Monitor, &library);
    assert!(names(&engine).iter().all(|name| name != "x"));
    engine.set_mode(Mode::Workspace, &library);
    assert_eq!(names(&engine)[0], "x");
}

#[test]
fn recent_images_do_not_repeat_and_the_latest_is_first() {
    let (dir, library) = library(8);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 2, &library);
    engine.next(&library);
    let recent = |engine: &Engine| -> Vec<String> {
        let name = |image: &PathBuf| image.file_stem().unwrap().to_str().unwrap().to_owned();
        engine.recent().iter().map(name).collect()
    };
    assert_eq!(recent(&engine), ["03", "04", "01", "02"]);
    engine.set(&workspace(1), &dir.path().join("01.jpg")).unwrap();
    assert_eq!(recent(&engine), ["01", "03", "04", "02"]);
    let _ = engine.upcoming(&library);
    assert_eq!(recent(&engine).len(), 4);
}

#[test]
fn a_chosen_image_also_ends_after_going_back() {
    let (dir, library) = library(12);
    let mut engine = engine(Mode::Workspace, Order::Sequential, 2, &library);
    engine.next(&library);
    engine.previous(&library);
    engine.set(&workspace(1), &dir.path().join("10.jpg")).unwrap();
    engine.next(&library);
    assert_eq!(names(&engine)[1], "04");
    assert_ne!(names(&engine)[0], "10");
    assert_distinct(&engine);
    engine.previous(&library);
    assert_eq!(names(&engine), ["10", "02"]);
}
