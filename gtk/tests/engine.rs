//! Needs ExifTool. Real RAW files are checked too when RETAG_SAMPLES points to a folder of them.
use retag::engine::{Engine, Job, Mode, Outcome, is_raw, to_values};
use retag::exiftool::{self, path_arg};
use retag::fields::Values;
use retag::store::Store;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering::SeqCst};
use std::{fs, time::Instant};

/// A folder of its own for every test, removed afterwards
struct Room {
    dir: PathBuf,
    engine: Engine,
}
impl Room {
    fn new() -> Self {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!("retag test %d {}-{}", std::process::id(), COUNT.fetch_add(1, SeqCst)));
        fs::create_dir_all(&dir).unwrap();
        let engine = Engine::new(&dir.join("data"), exiftool::find().expect("ExifTool is installed"));
        Self { dir, engine }
    }
    fn put(&self, name: &str) -> PathBuf {
        self.put_from(name, "base.jpeg")
    }
    fn put_from(&self, name: &str, base: &str) -> PathBuf {
        let p = self.dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::copy(base_file(base), &p).unwrap();
        p
    }
    fn exiftool(&self, p: &Path, args: &[&str]) {
        let mut all: Vec<Vec<u8>> = args.iter().map(|a| a.as_bytes().to_vec()).collect();
        all.extend([b"-overwrite_original".to_vec(), path_arg(p)]);
        let answer = self.engine.raw_tool.run(&all).unwrap();
        assert_eq!(answer.error(), None);
    }
    fn say(&self, p: &Path, args: &[&str]) -> String {
        let mut all: Vec<Vec<u8>> = args.iter().map(|a| a.as_bytes().to_vec()).collect();
        all.push(path_arg(p));
        String::from_utf8(self.engine.raw_tool.run(&all).unwrap().out).unwrap()
    }
    fn write(&self, p: &Path, edits: &Values) -> Outcome {
        self.engine.apply(&[Job { path: p.into(), edits: edits.clone(), ..Job::default() }]).unwrap().remove(0)
    }
}
impl Drop for Room {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn base_file(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../test").join(name)
}
fn values(list: &[(&'static str, &str)]) -> Values {
    list.iter().map(|(k, v)| (*k, v.to_string())).collect()
}
fn got(r: Outcome) -> Values {
    assert_eq!(r.error, None);
    r.photo.unwrap().values
}
fn full() -> Values {
    values(&[
        ("make", "SONY"), ("model", "ILCE-7M3"), ("lensModel", "FE 35mm F1.8"), ("lensMake", "Sony"), ("focalLength", "35"), ("focal35", "35"),
        ("fNumber", "2.8"), ("exposureTime", "1/250"), ("iso", "400"), ("date", "2024-05-01T10:20:30"), ("tz", "+02:00"),
        ("gps", "-33.85680, -70.50000"), ("altitude", "-12.5"), ("sublocation", "Vár"), ("city", "Győr"), ("state", "Győr-Moson-Sopron"),
        ("country", "Magyarország"), ("title", "Őszi táj"), ("caption", "Első sor\nMásodik & <sor> &amp;"), ("keywords", "ősz, táj"),
        ("artist", "Teszt Elek"), ("copyright", "© 2024 Teszt Elek"),
    ])
}

/// A plain Photoshop file: header, three empty sections, then uncompressed pixels
fn psd() -> Vec<u8> {
    let mut head = b"8BPS\0\x01\0\0\0\0\0\0\0\x03\0\0\0\x08\0\0\0\x08\0\x08\0\x03".to_vec();
    head.extend([0; 14]);
    head.extend([120; 192]);
    head
}

#[test]
fn every_field_survives_a_round_trip() {
    let room = Room::new();
    for base in ["base.jpeg", "base.png", "base.tiff", "base.webp", "base.psd"] {
        let p = room.put_from(&format!("Őszi képek/táj {base}"), if base == "base.psd" { "base.png" } else { base });
        if base == "base.psd" {
            fs::write(&p, psd()).unwrap();
        }
        let hash = || room.say(&p, &["-s3", "-ImageDataHash", "-api", "ImageHashType=SHA256"]);
        let before = hash();
        assert_eq!(got(room.write(&p, &full())), full(), "{base}");
        // ExifTool cannot fingerprint the picture in every format
        assert!(!before.is_empty() || base.ends_with("webp") || base.ends_with("psd"), "{base}");
        assert_eq!(hash(), before, "the picture in {base} is untouched");
        if base == "base.psd" {
            // ExifTool refuses to empty a PSD completely, so only some fields are removed here
            assert!(!got(room.write(&p, &values(&[("gps", ""), ("altitude", ""), ("artist", "")]))).contains_key("gps"));
        } else {
            let nothing: Values = full().into_keys().map(|k| (k, String::new())).collect();
            assert_eq!(got(room.write(&p, &nothing)), Values::new(), "every field can be removed from {base}");
        }
    }
}

#[test]
fn partial_edits_leave_the_rest_alone() {
    let room = Room::new();
    let p = room.put("partial.jpg");
    room.write(&p, &full());
    let mut want = full();
    want.extend(values(&[("city", "Budapest"), ("keywords", "ősz, táj, tó"), ("date", "2024-04-30T09:20:30")]));
    assert_eq!(got(room.write(&p, &values(&[("city", "Budapest"), ("addKeywords", "tó, ősz"), ("shift", "-1d 1:00")]))), want);
}

#[test]
fn text_arrives_exactly_as_typed() {
    let room = Room::new();
    let p = room.put("text.jpg");
    for text in ["A & B &amp; C &#65; <i>", r#"C:\new\table "quoted" $HOME @file %d 'x' `y` {z} [a|b] ~ \\"#, "= < > <=x +=1 -=2 # not a comment", "#[CSTR]\\n", "1.0", "007", "1e5", "-0.50", "2E+10", "日本語 🏔 ñ"] {
        let mut edits: Values = ["make", "model", "lensModel", "sublocation", "city", "state", "country", "title", "caption", "copyright"].map(|k| (k, text.to_string())).into();
        edits.extend(values(&[("artist", "Tom & Co"), ("keywords", "R&D, x\\y, \"q\", $1")]));
        let r = room.write(&p, &edits);
        assert_eq!(r.photo.as_ref().map(|x| &x.values), Some(&edits), "{text}");
        assert_eq!(r.error, None, "{text}");
    }
    let caption = values(&[("caption", "One\n\n\tTwo\\n &#10; $1\nme@example.com")]);
    assert_eq!(got(room.write(&p, &caption))["caption"], caption["caption"]);
    let left = fs::read_dir(room.dir.join("data/undo")).unwrap().flat_map(|d| fs::read_dir(d.unwrap().path()).unwrap()).filter(|f| f.as_ref().unwrap().path().extension().is_some_and(|x| x == "txt")).count();
    assert_eq!(left, 0, "nothing is left behind");
}

#[test]
fn old_values_do_not_linger_next_to_new_ones() {
    let room = Room::new();
    let p = room.put("stale.jpg");
    room.exiftool(&p, &["-IPTC:CodedCharacterSet=UTF8", "-IPTC:City=Old", "-IPTC:Keywords=old", "-IPTC:DateCreated=2001:01:01", "-IPTC:TimeCreated=01:01:01+00:00", "-IPTC:ObjectName=Old", "-IPTC:Caption-Abstract=Old", "-XMP-exif:GPSLatitude=1", "-XMP-exif:GPSLongitude=1", "-XMP-tiff:Model=Old", "-XMP-aux:Lens=Old"]);
    assert_eq!(got(room.write(&p, &full())), full());
    let all = room.say(&p, &["-a", "-G1", "-n", "-s", "-EXIF:all", "-XMP:all", "-IPTC:all"]);
    for line in ["City", "ObjectName", "DateCreated"] {
        assert!(all.contains(line), "{line} in {all}");
    }
    assert!(all.contains("2024:05:01") && !all.contains("2001") && !all.to_lowercase().contains(": old"), "{all}");
}

#[test]
fn undo_puts_back_the_exact_file_but_not_over_later_changes() {
    let room = Room::new();
    let (a, b) = (room.put("u1.jpg"), room.put("u2.jpg"));
    let original = fs::read(&a).unwrap();
    let time = fs::metadata(&a).unwrap().modified().unwrap();
    let edits = values(&[("city", "X")]);
    room.engine.apply(&[a.clone(), b.clone()].map(|path| Job { path, edits: edits.clone(), ..Job::default() })).unwrap();
    assert_ne!(fs::read(&a).unwrap(), original);
    assert_eq!(room.engine.undo_count(), 2);
    let mut changed = fs::read(&b).unwrap();
    changed.push(b'x');
    fs::write(&b, &changed).unwrap();
    let u = room.engine.undo().unwrap();
    assert_eq!(fs::read(&a).unwrap(), original);
    assert!(fs::metadata(&a).unwrap().modified().unwrap().duration_since(time).unwrap_or_default().as_millis() < 2);
    assert_eq!(fs::read(&b).unwrap(), changed);
    assert_eq!((u.photos.len(), u.skipped.len(), room.engine.undo_count()), (1, 1, 0));
    // Only the last few writes are kept
    for _ in 0..5 {
        room.write(&a, &edits);
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(fs::read_dir(room.dir.join("data/undo")).unwrap().count(), 3);
}

#[test]
fn restore_fills_gaps_and_never_touches_the_raw() {
    let room = Room::new();
    let src = room.put_from("raw/DSC01234.ARW", "base.tiff");
    room.exiftool(&src, &["-Make=SONY", "-Model=ILCE-7M3", "-LensModel=FE 35mm F1.8", "-FNumber=1.8", "-ExposureTime=1/3", "-ISO=100", "-DateTimeOriginal=2024:05:01 10:20:30", "-ExposureProgram=Manual", "-Orientation#=6"]);
    let bytes = fs::read(&src).unwrap();
    let out = room.put("exports/DSC01234_16x9.jpg");
    room.write(&out, &values(&[("iso", "999"), ("city", "Eger")]));
    let m = room.engine.match_raws(std::slice::from_ref(&out), &room.dir.join("raw")).remove(0);
    assert_eq!(m.choice.as_ref(), Some(&src));
    let pairs = [(out.clone(), src.clone())];
    let want = values(&[("make", "SONY"), ("model", "ILCE-7M3"), ("lensModel", "FE 35mm F1.8"), ("fNumber", "1.8"), ("exposureTime", "1/3"), ("iso", "999"), ("date", "2024-05-01T10:20:30"), ("city", "Eger")]);
    assert_eq!(got(room.engine.restore(&pairs, Mode::Missing).unwrap().remove(0)), want);
    assert_eq!(room.say(&out, &["-n", "-s3", "-ExposureProgram"]).trim(), "1");
    assert_eq!(room.say(&out, &["-n", "-s3", "-Orientation"]), "", "an already turned export must not be turned again");
    let all = got(room.engine.restore(&pairs, Mode::Replace).unwrap().remove(0));
    assert_eq!((all["iso"].as_str(), all["city"].as_str()), ("100", "Eger"));
    assert!(room.write(&src, &values(&[("city", "X")])).error.is_some());
    assert_eq!(fs::read(&src).unwrap(), bytes);
    assert_eq!(room.engine.read(&src).turn, 6);
}

#[test]
fn repeated_raw_names_are_settled_by_date_or_left_to_the_person() {
    let room = Room::new();
    let (a, b) = (room.put_from("rep/a/DSC05555.ARW", "base.tiff"), room.put_from("rep/b/DSC05555.ARW", "base.tiff"));
    room.exiftool(&a, &["-DateTimeOriginal=2020:01:01 00:00:00"]);
    room.exiftool(&b, &["-DateTimeOriginal=2023:01:01 00:00:00"]);
    let (x, y) = (room.put("out/DSC05555.jpg"), room.put("out/DSC05555-2.jpg"));
    room.write(&x, &values(&[("date", "2023-01-01T00:00:00")]));
    let m = room.engine.match_raws(&[x, y], &room.dir.join("rep"));
    assert_eq!((m[0].choice.as_ref(), m[1].choice.as_ref(), m[1].candidates.len()), (Some(&b), None, 2));
}

#[test]
fn problems_are_reported_per_photo_and_leave_the_file_alone() {
    let room = Room::new();
    let broken = room.dir.join("broken.jpg");
    fs::write(&broken, "not a photo").unwrap();
    let city = values(&[("city", "X")]);
    let locked = room.put("locked.jpg");
    let mut rights = fs::metadata(&locked).unwrap().permissions();
    rights.set_readonly(true);
    fs::set_permissions(&locked, rights).unwrap();
    let jobs = [(broken.clone(), city.clone()), (room.put("nodate.jpg"), values(&[("shift", "+1:00")])), (room.dir.join("missing.jpg"), city.clone()), (locked, city.clone()), (room.put("good.jpg"), city)];
    let r = room.engine.apply(&jobs.map(|(path, edits)| Job { path, edits, ..Job::default() })).unwrap();
    let errors: Vec<_> = r.iter().map(|x| x.error.clone().unwrap_or_default()).collect();
    println!("{errors:?}");
    assert_eq!(errors.iter().map(String::is_empty).collect::<Vec<_>>(), [false, false, false, false, true]);
    assert!(errors.iter().all(|e| !e.contains(&*room.dir.to_string_lossy())), "the path is not repeated");
    assert_eq!(fs::read_to_string(&broken).unwrap(), "not a photo");
}

#[test]
fn long_paths_and_folders() {
    let room = Room::new();
    let p = room.put(&format!("{}/{}/Őszi.jpg", "d".repeat(120), "e".repeat(120)));
    room.put(".hidden/no.jpg");
    room.put("notes.txt");
    assert_eq!(room.engine.expand(&[room.dir.clone(), p.clone()]), std::slice::from_ref(&p));
    assert_eq!(got(room.write(&p, &values(&[("city", "Győr")])))["city"], "Győr");
}

#[cfg(unix)]
#[test]
fn links_and_odd_names() {
    use std::os::unix::{ffi::OsStrExt, fs::symlink};
    let room = Room::new();
    let real = room.put("real.jpg");
    let original = fs::read(&real).unwrap();
    let link = room.dir.join("link.jpg");
    symlink(&real, &link).unwrap();
    assert_eq!(got(room.write(&link, &values(&[("city", "Vác")])))["city"], "Vác");
    assert!(fs::symlink_metadata(&link).unwrap().is_symlink(), "a link stays a link");
    assert_eq!(room.engine.read(&real).values["city"], "Vác");
    let u = room.engine.undo().unwrap();
    assert_eq!((u.photos[0].path.clone(), fs::read(&real).unwrap()), (link, original.clone()));
    for name in [&b"caf\xe9.jpg"[..], b"two\nlines.jpg", b" space .jpg", b"#hash\\t.jpg", b"-dash.jpg", b"%d *?.jpg"] {
        if cfg!(target_os = "macos") && str::from_utf8(name).is_err() {
            continue; // a Mac does not allow such names
        }
        let p = room.dir.join("odd").join(std::ffi::OsStr::from_bytes(name));
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(&p, &original).unwrap();
        assert_eq!(got(room.write(&p, &values(&[("city", "Vác")])))["city"], "Vác", "{p:?}");
        assert_eq!(room.engine.undo().unwrap().photos.len(), 1, "{p:?}");
        assert_eq!(fs::read(&p).unwrap(), original);
    }
}

#[test]
fn a_big_batch() {
    let room = Room::new();
    let jobs: Vec<Job> = (0..60).map(|i| Job { path: room.put(&format!("batch/{i}.jpg")), edits: full(), ..Job::default() }).collect();
    let t = Instant::now();
    let r = room.engine.apply(&jobs).unwrap();
    println!("60 photos in {:?}", t.elapsed());
    assert!(r.iter().all(|x| x.error.is_none()));
    assert!(r.iter().zip(&jobs).all(|(a, b)| a.path == b.path));
}

#[test]
fn presets_and_settings_survive_even_a_damaged_file() {
    let room = Room::new();
    let dir = room.dir.join("saved");
    let store = Store::new(&dir).unwrap();
    let mut presets = store.presets();
    assert_eq!(presets[0].name, "Sony A7 III");
    // The way the first version of the app saved them
    fs::write(dir.join("presets.json"), r#"[{"id":"1","name":"Kit","group":"lens","fields":{"lensModel":"FE 28-70mm","focalLength":""}}]"#).unwrap();
    presets = store.presets();
    assert_eq!((presets[0].name.as_str(), presets[0].fields.len()), ("Kit", 2));
    store.save_presets(&presets).unwrap();
    assert_eq!(store.presets(), presets);
    fs::write(dir.join("settings.json"), "{ broken").unwrap();
    assert!(store.settings().is_empty());
    assert!(fs::read_dir(&dir).unwrap().any(|e| e.unwrap().file_name().to_string_lossy().starts_with("settings.json.damaged-")));
}

#[test]
fn real_raw_files() {
    let Some(samples) = std::env::var_os("RETAG_SAMPLES").map(PathBuf::from) else {
        return println!("Skipped: RETAG_SAMPLES is not set");
    };
    let room = Room::new();
    let raws: Vec<_> = fs::read_dir(&samples).unwrap().map(|e| e.unwrap().path()).filter(|p| is_raw(p)).collect();
    assert!(!raws.is_empty());
    for raw in raws {
        let before = fs::read(&raw).unwrap();
        let out = room.put(&format!("{}_16x9.jpg", raw.file_stem().unwrap().to_string_lossy()));
        let m = room.engine.match_raws(std::slice::from_ref(&out), &samples).remove(0);
        assert_eq!(m.choice.as_ref(), Some(&raw));
        let known = to_values(&room.engine.read_tags(&raw).unwrap());
        assert_eq!(got(room.engine.restore(&[(out, raw.clone())], Mode::Missing).unwrap().remove(0)), known);
        for k in ["make", "model", "lensModel", "focalLength", "fNumber", "exposureTime", "iso", "date"] {
            assert!(known.contains_key(k), "{k} is known for {raw:?}");
        }
        assert!(fs::read(&raw).unwrap() == before, "the RAW is untouched");
        println!("{:?} {:?}", raw.file_name().unwrap(), known);
    }
}
