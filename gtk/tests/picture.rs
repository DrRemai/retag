//! Photos and RAW previews have to appear the right way up, however the camera was held.
use gtk::gdk_pixbuf::{Colorspace, Pixbuf};
use gtk::glib::Bytes;
use gtk::prelude::*;
use retag::engine::{Engine, Job, is_writable};
use retag::exiftool::{self, path_arg};
use retag::fields::Values;
use retag::picture::{Pixels, load, turn_of};
use std::path::Path;

const WIDTH: usize = 96;
const HEIGHT: usize = 64;

/// Red, green, blue and white quarters, starting at the top left
fn colour(x: usize, y: usize, width: usize, height: usize) -> [u8; 3] {
    match (x < width / 2, y < height / 2) {
        (true, true) => [255, 0, 0],
        (false, true) => [0, 255, 0],
        (true, false) => [0, 0, 255],
        (false, false) => [255, 255, 255],
    }
}
/// The same upright picture, stored the way each orientation in the Exif standard describes
fn stored(turn: u8) -> Pixbuf {
    let (w, h) = if turn >= 5 { (HEIGHT, WIDTH) } else { (WIDTH, HEIGHT) };
    let mut bytes = Vec::new();
    for row in 0..h {
        for col in 0..w {
            let (x, y) = match turn {
                1 => (col, row),
                2 => (WIDTH - 1 - col, row),
                3 => (WIDTH - 1 - col, HEIGHT - 1 - row),
                4 => (col, HEIGHT - 1 - row),
                5 => (row, col),
                6 => (WIDTH - 1 - row, col),
                7 => (WIDTH - 1 - row, HEIGHT - 1 - col),
                _ => (row, HEIGHT - 1 - col),
            };
            bytes.extend(colour(x, y, WIDTH, HEIGHT));
        }
    }
    Pixbuf::from_bytes(&Bytes::from_owned(bytes), Colorspace::Rgb, false, 8, w as i32, h as i32, w as i32 * 3)
}
fn is_upright(p: &Pixels, size: (i32, i32), what: &str) {
    assert_eq!((p.width, p.height), size, "{what}");
    let (w, h) = (p.width as usize, p.height as usize);
    let mut data = vec![0; w * h * 4];
    p.texture().download(&mut data, w * 4);
    for (x, y) in [(w / 4, h / 4), (w * 3 / 4, h / 4), (w / 4, h * 3 / 4), (w * 3 / 4, h * 3 / 4)] {
        let at = (y * w + x) * 4;
        let (is, wanted) = ([data[at + 2], data[at + 1], data[at]], colour(x, y, w, h));
        assert!(is.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 40), "{what}: {is:?} at {x}, {y} should be {wanted:?}");
    }
}

#[test]
fn photos_and_previews_are_upright() {
    let dir = std::env::temp_dir().join(format!("retag-picture-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let engine = Engine::new(&dir.join("data"), exiftool::find().expect("ExifTool is installed"));
    let tag = |file: &Path, args: &[String]| {
        let mut all: Vec<Vec<u8>> = args.iter().map(|a| a.clone().into_bytes()).collect();
        all.extend([b"-n".to_vec(), b"-overwrite_original".to_vec(), path_arg(file)]);
        assert_eq!(engine.raw_tool.run(&all).unwrap().error(), None);
    };
    for turn in 1..=8 {
        let photo = dir.join(format!("{turn}.jpg"));
        stored(turn).savev(&photo, "jpeg", &[("quality", "100")]).unwrap();
        let bare = std::fs::read(&photo).unwrap();
        assert_eq!(turn_of(&bare), None);
        tag(&photo, &[format!("-IFD0:Orientation={turn}")]);
        let tagged = std::fs::read(&photo).unwrap();
        assert_eq!(turn_of(&tagged), Some(turn));
        assert_eq!(turn_of(&tagged[..24]), None, "a cut-off file is no problem");
        is_upright(&load(&engine, &photo, false, 1, 500, false).unwrap(), (96, 64), &format!("photo {turn}"));
        is_upright(&load(&engine, &photo, false, 1, 48, false).unwrap(), (48, 32), &format!("small photo {turn}"));

        // A RAW holds its preview the way the sensor saw it, and only the RAW itself says which way is up.
        // ExifTool cannot add a preview to a TIFF, so a JPEG plays the part.
        let (made, raw) = (dir.join("made.jpg"), dir.join(format!("{turn}.ARW")));
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("../test/base.jpeg"), &made).unwrap();
        let preview = dir.join("preview.jpg");
        std::fs::write(&preview, &bare).unwrap();
        tag(&made, &[format!("-IFD0:Orientation={turn}"), format!("-ThumbnailImage<={}", preview.display())]);
        std::fs::rename(&made, &raw).unwrap();
        let read = engine.read(&raw);
        assert_eq!((read.raw, read.turn), (true, turn));
        is_upright(&load(&engine, &raw, true, read.turn, 500, true).unwrap(), (96, 64), &format!("RAW {turn}"));
    }
    assert_eq!(turn_of(&[]), None);
    assert!(load(&engine, &dir.join("missing.jpg"), false, 1, 100, false).is_none());
    // Windows keeps the folder as long as ExifTool runs in it
    drop(engine);
    std::fs::remove_dir_all(&dir).unwrap();
}

/// RETAG_PICTURES=<folder> tries photos of your own, in any format. They are copied first.
#[test]
fn own_pictures_show_and_keep_their_values() {
    let Some(pictures) = std::env::var_os("RETAG_PICTURES") else {
        return println!("Skipped: RETAG_PICTURES is not set");
    };
    let dir = std::env::temp_dir().join(format!("retag-own-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let engine = Engine::new(&dir.join("data"), exiftool::find().expect("ExifTool is installed"));
    for from in engine.expand(&[pictures.into()]).into_iter().filter(|p| is_writable(p)) {
        let file = dir.join(from.file_name().unwrap());
        std::fs::copy(&from, &file).unwrap();
        let size = |when: &str| load(&engine, &file, false, 1, 400, false).map(|p| (p.width, p.height)).unwrap_or_else(|| panic!("{file:?} shows {when}"));
        let (before, had) = (size("before"), engine.read(&file).values);
        let new: Values = [("make", "SONY"), ("lensModel", "FE 35mm F1.8"), ("exposureTime", "1/250"), ("date", "2024-05-01T10:20:30"), ("gps", "46.90000, 17.89000"), ("city", "Győr"), ("keywords", "ősz, táj"), ("artist", "Teszt Elek")].map(|(k, v)| (k, v.to_string())).into();
        let done = engine.apply(&[Job { path: file.clone(), edits: new.clone(), ..Job::default() }]).unwrap().remove(0);
        assert_eq!(done.error, None, "{file:?}");
        let mut want = had;
        want.extend(new);
        assert_eq!(done.photo.unwrap().values, want, "{file:?}");
        assert_eq!(size("after"), before, "{file:?}");
        println!("{:?} {before:?}", file.file_name().unwrap());
    }
    drop(engine);
    std::fs::remove_dir_all(&dir).unwrap();
}
