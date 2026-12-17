use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::{Duration, SystemTime},
};

use image::{ImageFormat, Rgb, RgbImage, Rgba, RgbaImage};
use mindo_core::{
    Cache, CacheError, Library, Target,
    cache::{Job, Worker},
};
use tempfile::TempDir;

const WALLPAPER: Target = Target::Wallpaper { width: 160, height: 90 };
const THUMBNAIL: Target = Target::Thumbnail { size: 64 };
const PLENTY: u64 = 1 << 30;

const RED: [u8; 3] = [220, 30, 30];
const GREEN: [u8; 3] = [30, 200, 30];
const BLUE: [u8; 3] = [30, 30, 220];

struct Fixture {
    dir: TempDir,
    cache: Arc<Cache>,
}

impl Fixture {
    fn new(limit: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let cache = Arc::new(Cache::open(&dir.path().join("cache"), limit).unwrap());
        Self { dir, cache }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn plain(&self, name: &str, colour: [u8; 3]) -> PathBuf {
        let path = self.path(name);
        RgbImage::from_pixel(320, 180, Rgb(colour)).save(&path).unwrap();
        path
    }

    fn files(&self) -> usize {
        fs::read_dir(self.path("cache")).unwrap().count()
    }
}

fn open(path: &Path) -> RgbImage {
    image::open(path).unwrap().into_rgb8()
}

fn assert_colour(image: &RgbImage, (x, y): (u32, u32), expected: [u8; 3]) {
    let found = image.get_pixel(x, y).0;
    let close = found.iter().zip(expected).all(|(&a, b)| a.abs_diff(b) <= 12);
    assert!(close, "at {x},{y}: {found:?} instead of {expected:?}");
}

#[test]
fn crops_around_the_centre_like_zoom() {
    let fixture = Fixture::new(PLENTY);
    // Covering 160x90 from 600x180 leaves the middle 320, in green.
    let wide = RgbImage::from_fn(600, 180, |x, _| match x {
        0..140 => Rgb(RED),
        140..460 => Rgb(GREEN),
        _ => Rgb(BLUE),
    });
    let path = fixture.path("wide.png");
    wide.save(&path).unwrap();
    let files = fixture.cache.prepare(&path, &[WALLPAPER, THUMBNAIL]).unwrap();

    let wallpaper = open(&files[0]);
    assert_eq!(wallpaper.dimensions(), (160, 90));
    for point in [(2, 2), (157, 2), (80, 45), (2, 87), (157, 87)] {
        assert_colour(&wallpaper, point, GREEN);
    }
    let thumbnail = open(&files[1]);
    assert_eq!(thumbnail.dimensions(), (64, 19));
    assert_colour(&thumbnail, (3, 9), RED);
    assert_colour(&thumbnail, (60, 9), BLUE);
}

#[test]
fn small_images_are_cropped_but_not_enlarged() {
    let fixture = Fixture::new(PLENTY);
    let path = fixture.path("small.png");
    RgbImage::from_pixel(80, 80, Rgb(RED)).save(&path).unwrap();
    let files = fixture.cache.prepare(&path, &[WALLPAPER]).unwrap();
    assert_eq!(open(&files[0]).dimensions(), (80, 45));
}

#[test]
fn each_monitor_size_has_its_file() {
    let fixture = Fixture::new(PLENTY);
    let path = fixture.plain("a.png", RED);
    let portrait = Target::Wallpaper { width: 90, height: 160 };
    let files = fixture.cache.prepare(&path, &[WALLPAPER, portrait]).unwrap();
    assert_eq!(open(&files[0]).dimensions(), (160, 90));
    assert_eq!(open(&files[1]).dimensions(), (90, 160));
    assert_eq!(fixture.cache.stats().wallpapers, 2);
}

/// Every EXIF orientation must end up with red at the top left, green at the
/// top right and blue at the bottom left.
#[test]
fn respects_the_exif_orientation() {
    let fixture = Fixture::new(PLENTY);
    let (width, height) = (320, 180);
    for orientation in 1..=8u8 {
        // Where each stored pixel is seen, according to the EXIF standard.
        let swapped = orientation >= 5;
        let (w, h) = if swapped { (height, width) } else { (width, height) };
        let stored = RgbImage::from_fn(w, h, |x, y| {
            let (x, y) = match orientation {
                1 => (x, y),
                2 => (w - 1 - x, y),
                3 => (w - 1 - x, h - 1 - y),
                4 => (x, h - 1 - y),
                5 => (y, x),
                6 => (h - 1 - y, x),
                7 => (h - 1 - y, w - 1 - x),
                _ => (y, w - 1 - x),
            };
            match (x < width / 2, y < height / 2) {
                (true, true) => Rgb(RED),
                (false, true) => Rgb(GREEN),
                (true, false) => Rgb(BLUE),
                (false, false) => Rgb([128; 3]),
            }
        });
        let mut exif = b"Exif\0\0II*\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0".to_vec();
        exif.extend([orientation, 0, 0, 0, 0, 0, 0, 0]);
        let path = fixture.path(&format!("{orientation}.jpg"));
        let mut encoder = jpeg_encoder::Encoder::new_file(&path, 95).unwrap();
        encoder.add_app_segment(1, exif).unwrap();
        encoder.encode(&stored, w as u16, h as u16, jpeg_encoder::ColorType::Rgb).unwrap();

        let files = fixture.cache.prepare(&path, &[WALLPAPER, THUMBNAIL]).unwrap();
        for (file, size) in files.iter().zip([(160, 90), (64, 36)]) {
            let result = open(file);
            assert_eq!(result.dimensions(), size, "orientation {orientation}");
            let (right, bottom) = (size.0 - 6, size.1 - 6);
            assert_colour(&result, (5, 5), RED);
            assert_colour(&result, (right, 5), GREEN);
            assert_colour(&result, (5, bottom), BLUE);
        }
    }
}

#[test]
fn transparency_and_wrong_extensions() {
    let fixture = Fixture::new(PLENTY);
    let path = fixture.path("really-a-png.jpg");
    RgbaImage::from_pixel(320, 180, Rgba([255, 255, 255, 0]))
        .save_with_format(&path, ImageFormat::Png)
        .unwrap();
    let files = fixture.cache.prepare(&path, &[WALLPAPER]).unwrap();
    assert_colour(&open(&files[0]), (80, 45), [40, 40, 40]);
}

#[test]
fn keeps_the_colour_profile() {
    let fixture = Fixture::new(PLENTY);
    let path = fixture.path("profile.jpg");
    let profile = b"not a real profile, but it must arrive intact";
    let mut encoder = jpeg_encoder::Encoder::new_file(&path, 90).unwrap();
    encoder.add_icc_profile(profile).unwrap();
    encoder.encode(&[90; 320 * 180 * 3], 320, 180, jpeg_encoder::ColorType::Rgb).unwrap();
    let files = fixture.cache.prepare(&path, &[WALLPAPER]).unwrap();
    let bytes = fs::read(&files[0]).unwrap();
    assert!(bytes.windows(profile.len()).any(|window| window == profile));
}

#[test]
fn reuses_files_and_notices_changes() {
    let fixture = Fixture::new(PLENTY);
    let path = fixture.plain("a.png", RED);
    assert!(fixture.cache.lookup(&path, WALLPAPER).unwrap().is_none());
    let first = fixture.cache.prepare(&path, &[WALLPAPER]).unwrap();
    let written = fs::metadata(&first[0]).unwrap().modified().unwrap();
    assert_eq!(fixture.cache.prepare(&path, &[WALLPAPER]).unwrap(), first);
    assert_eq!(fs::metadata(&first[0]).unwrap().modified().unwrap(), written);

    fixture.plain("a.png", BLUE);
    File::open(&path).unwrap().set_modified(SystemTime::now() + Duration::from_secs(5)).unwrap();
    assert!(fixture.cache.lookup(&path, WALLPAPER).unwrap().is_none());
    let second = fixture.cache.prepare(&path, &[WALLPAPER]).unwrap();
    assert_ne!(first, second);
    assert_colour(&open(&second[0]), (80, 45), BLUE);
    assert!(!first[0].exists());
    assert_eq!(fixture.files(), 1);
}

#[test]
fn damaged_and_missing_originals_are_different_errors() {
    let fixture = Fixture::new(PLENTY);
    let whole = fs::read(fixture.plain("whole.png", RED)).unwrap();
    for (name, content) in [
        ("empty.jpg", &b""[..]),
        ("text.jpg", b"this is not an image"),
        ("cut.png", &whole[..whole.len() / 2]),
    ] {
        let path = fixture.path(name);
        fs::write(&path, content).unwrap();
        let error = fixture.cache.prepare(&path, &[WALLPAPER]).unwrap_err();
        assert!(matches!(error, CacheError::Damaged { .. }), "{error}");
        assert!(error.to_string().contains(name));
    }
    let error = fixture.cache.prepare(&fixture.path("gone.jpg"), &[WALLPAPER]).unwrap_err();
    assert!(matches!(error, CacheError::Source { .. }), "{error}");
    assert_eq!(fixture.files(), 0);
}

/// Puts a file's last use in the past.
fn age(file: &Path, hours: u64) {
    let past = SystemTime::now() - Duration::from_secs(hours * 3600);
    File::open(file).unwrap().set_modified(past).unwrap();
}

#[test]
fn removes_the_least_recently_used_wallpapers_first() {
    let fixture = Fixture::new(PLENTY);
    let mut images = Vec::new();
    let mut files = Vec::new();
    for number in 0..4 {
        let image = fixture.plain(&format!("{number}.png"), RED);
        files.push(fixture.cache.prepare(&image, &[WALLPAPER, THUMBNAIL]).unwrap());
        images.push(image);
    }
    for (index, pair) in files.iter().enumerate() {
        age(&pair[0], 40 - index as u64);
        age(&pair[1], 90);
    }

    let cache = Cache::open(&fixture.path("cache"), PLENTY).unwrap();
    // Image 0 is the oldest, but it has just been used; 1 is on display.
    cache.lookup(&images[0], WALLPAPER).unwrap().unwrap();
    cache.set_in_use(&files[1][..1]);
    let size = fs::metadata(&files[0][0]).unwrap().len();
    cache.set_limit(cache.stats().bytes() - size);
    let left: Vec<_> = files.iter().map(|pair| pair[0].exists()).collect();
    assert_eq!(left, [true, true, false, true]);
    assert!(files.iter().all(|pair| pair[1].exists()));
    assert!(!cache.has_room());

    // The limit also applies when opening, and to new files.
    let limit = cache.stats().bytes() - size;
    let cache = Cache::open(&fixture.path("cache"), limit).unwrap();
    assert!(cache.stats().bytes() <= limit);
    let new = cache.prepare(&fixture.plain("new.png", BLUE), &[WALLPAPER]).unwrap();
    assert!(new[0].exists());
    assert!(cache.stats().bytes() <= limit);
}

#[test]
fn recovers_if_the_cache_is_emptied() {
    let fixture = Fixture::new(PLENTY);
    let image = fixture.plain("a.png", RED);
    fixture.cache.prepare(&image, &[WALLPAPER]).unwrap();
    fs::remove_dir_all(fixture.path("cache")).unwrap();
    assert!(fixture.cache.lookup(&image, WALLPAPER).unwrap().is_none());
    assert_eq!(fixture.cache.stats().bytes(), 0);
    assert!(fixture.cache.prepare(&image, &[WALLPAPER]).unwrap()[0].exists());
}

#[test]
fn prune_forgets_images_outside_the_library() {
    let fixture = Fixture::new(PLENTY);
    let folder = fixture.path("pictures");
    fs::create_dir(&folder).unwrap();
    let kept = fixture.plain("pictures/kept.png", RED);
    let gone = fixture.plain("pictures/gone.png", RED);
    fixture.cache.prepare(&kept, &[WALLPAPER]).unwrap();
    fixture.cache.prepare(&gone, &[WALLPAPER, THUMBNAIL]).unwrap();
    let foreign = fixture.path("cache/holiday.jpg");
    fs::write(&foreign, "not ours").unwrap();

    fs::remove_file(gone).unwrap();
    // A folder that cannot be read may come back.
    fixture.cache.prune(&Library::scan(&[folder.clone(), fixture.path("unmounted")]));
    assert_eq!(fixture.files(), 4);
    fixture.cache.prune(&Library::scan(&[folder]));
    assert_eq!(fixture.files(), 2);
    assert!(fixture.cache.lookup(&kept, WALLPAPER).unwrap().is_some());
    assert!(foreign.exists());
}

#[test]
fn worker_prepares_in_the_background_and_survives_damaged_files() {
    let fixture = Fixture::new(PLENTY);
    let (sender, receiver) = mpsc::channel();
    let worker = Worker::new(Arc::clone(&fixture.cache), 2, move |report| {
        sender.send(report).unwrap();
    })
    .unwrap();
    let damaged = fixture.path("damaged.jpg");
    fs::write(&damaged, "nothing").unwrap();
    let job = |image: PathBuf| Job { image, targets: vec![WALLPAPER, THUMBNAIL] };
    worker.fill([job(damaged.clone())]);
    worker.fill((0..6).map(|n| job(fixture.plain(&format!("{n}.png"), RED))));
    worker.request([job(damaged.clone()), job(fixture.plain("urgent.png", BLUE))]);

    let mut good = 0;
    while good < 7 {
        let report = receiver.recv_timeout(Duration::from_secs(20)).unwrap();
        match report.result {
            Ok(files) => {
                assert_eq!(files.len(), 2);
                good += 1;
            }
            Err(error) => {
                assert!(matches!(error, CacheError::Damaged { .. }));
                assert_eq!(report.job.image, damaged);
            }
        }
    }
    drop(worker);
    assert_eq!(fixture.cache.stats().wallpapers, 7);
}

#[test]
fn filling_stops_when_the_cache_is_full() {
    let fixture = Fixture::new(PLENTY);
    let used = fixture.plain("used.png", RED);
    let wallpaper = fixture.cache.prepare(&used, &[WALLPAPER]).unwrap().remove(0);
    fixture.cache.set_in_use(std::slice::from_ref(&wallpaper));
    fixture.cache.set_limit(fixture.cache.stats().bytes());

    let (sender, receiver) = mpsc::channel();
    let worker =
        Worker::new(Arc::clone(&fixture.cache), 1, move |r| sender.send(r).unwrap()).unwrap();
    worker.fill([Job { image: fixture.plain("b.png", BLUE), targets: vec![WALLPAPER, THUMBNAIL] }]);
    let report = receiver.recv_timeout(Duration::from_secs(20)).unwrap();
    assert_eq!(report.job.targets, [THUMBNAIL]);
    drop(worker);
    assert_eq!(fixture.cache.stats().wallpapers, 1);
    assert!(wallpaper.exists());
}

#[test]
fn parts_are_joined_in_their_place() {
    use mindo_core::cache::{Part, compose};

    let dir = tempfile::tempdir().unwrap();
    let solid = |name: &str, colour: [u8; 3], size: (u32, u32)| {
        let path = dir.path().join(name);
        image::RgbImage::from_pixel(size.0, size.1, image::Rgb(colour)).save(&path).unwrap();
        path
    };
    let part = |file, x, y, width, height| Part { file, x, y, width, height };
    let parts = [
        part(solid("red.png", [250, 0, 0], (200, 100)), 0, 0, 200, 100),
        // Another size, so it has to be fitted.
        part(solid("blue.png", [0, 0, 250], (50, 50)), 200, 20, 100, 60),
    ];
    let joined = image::load_from_memory(&compose(&parts, 300, 100).unwrap()).unwrap().into_rgb8();
    assert_eq!(joined.dimensions(), (300, 100));
    for ((x, y), expected) in
        [((100, 50), [250, 0, 0]), ((250, 50), [0, 0, 250]), ((250, 5), [0, 0, 0])]
    {
        let found = joined.get_pixel(x, y).0;
        let close = found.iter().zip(expected).all(|(a, b)| a.abs_diff(b) < 12);
        assert!(close, "{x},{y}: {found:?}");
    }
}
