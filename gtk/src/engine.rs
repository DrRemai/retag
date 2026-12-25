//! Reads and writes photo metadata through ExifTool.
use crate::exiftool::{ExifTool, path_arg};
use crate::fields::{self as f, Values};
use crate::matching;
use gtk::gio;
use gtk::prelude::*;
use serde_json::{Map, Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{fs, io};

pub const WRITABLE: &[&str] = &["jpg", "jpeg", "png", "tif", "tiff", "webp", "heic", "heif", "avif", "jxl", "psd"];
pub const RAW: &[&str] = &[
    "arw", "sr2", "srf", // Sony
    "cr3", "cr2", "crw", // Canon
    "nef", "nrw", // Nikon
    "raf", // Fujifilm
    "orf", "ori", // Olympus, OM System
    "rw2", // Panasonic
    "rwl", // Leica
    "pef", // Pentax
    "dng", // Adobe, Leica, Ricoh, phones, drones
    "srw", // Samsung
    "x3f", // Sigma
    "3fr", "fff", // Hasselblad
    "iiq", // Phase One
    "gpr", // GoPro
    "erf", "mef", "mos", "mrw", "kdc", "dcr", // Epson, Mamiya, Leaf, Minolta, Kodak
];
fn ext(p: &Path) -> String {
    p.extension().unwrap_or_default().to_string_lossy().to_lowercase()
}
pub fn is_writable(p: &Path) -> bool {
    WRITABLE.contains(&ext(p).as_str())
}
pub fn is_raw(p: &Path) -> bool {
    RAW.contains(&ext(p).as_str())
}

const KEEP_BATCHES: usize = 3;
const WORKERS: usize = 4;
/// Separates the entries of a list; never part of a text a person types
const SEP: &str = "\u{1f}";
/// Shooting details worth restoring from a RAW that have no box of their own in the interface
const RAW_EXTRAS: [&str; 8] = ["ExposureProgram", "MeteringMode", "Flash", "WhiteBalance", "ExposureCompensation", "LightSource", "SceneCaptureType", "LensInfo"];

#[derive(Clone, Debug, Default)]
pub struct Photo {
    pub path: PathBuf,
    pub raw: bool,
    pub writable: bool,
    /// Which way is up in the previews of a RAW, as an EXIF orientation from 1 to 8
    pub turn: u8,
    pub values: Values,
    pub error: Option<String>,
}
#[derive(Clone, Debug, Default)]
pub struct Job {
    pub path: PathBuf,
    pub edits: Values,
    /// Further tags, written as they are
    pub extras: Vec<(String, String)>,
    pub failed: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Outcome {
    pub path: PathBuf,
    pub photo: Option<Photo>,
    pub error: Option<String>,
}
#[derive(Clone, Debug)]
pub struct Match {
    pub path: PathBuf,
    pub candidates: Vec<PathBuf>,
    pub choice: Option<PathBuf>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Mode {
    /// Fills gaps only
    Missing,
    /// Takes every value the RAW has
    Replace,
}
#[derive(Default)]
pub struct Undone {
    pub photos: Vec<Photo>,
    pub skipped: Vec<(PathBuf, String)>,
}

type Tags = Map<String, Value>;

/// Works through a list with a few helpers at once, keeping the order of the results
pub fn parallel<T: Sync, R: Send + Sync>(items: &[T], work: impl Fn(usize, &T) -> R + Sync) -> Vec<R> {
    let next = AtomicUsize::new(0);
    let out: Vec<OnceLock<R>> = items.iter().map(|_| OnceLock::new()).collect();
    std::thread::scope(|s| {
        for _ in 0..WORKERS.min(items.len()) {
            s.spawn(|| {
                while let Some(item) = { let i = next.fetch_add(1, SeqCst); items.get(i).map(|x| (i, x)) } {
                    let _ = out[item.0].set(work(item.0, item.1));
                }
            });
        }
    });
    out.into_iter().map(|r| r.into_inner().expect("every item was worked on")).collect()
}

/// Puts numbers in quotes, so a title like "1.0" or "1e5" is read exactly as it was written
fn quoted(json: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(json.len() + 512);
    let (mut in_text, mut escaped, mut bare) = (false, false, false);
    for &b in json {
        let part_of_bare = !in_text && (b.is_ascii_alphanumeric() || b"+-.".contains(&b));
        if part_of_bare != bare {
            out.push(b'"');
            bare = part_of_bare;
        }
        if in_text {
            in_text = escaped || b != b'"';
            escaped = !escaped && b == b'\\';
        } else {
            in_text = b == b'"';
        }
        out.push(b);
    }
    out
}
fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        v => v.to_string(),
    }
}
/// Cameras pad empty names with spaces or zero bytes
fn list(v: Option<&Value>) -> Vec<String> {
    let all: Vec<String> = match v {
        None | Some(Value::Null) => vec![],
        Some(Value::Array(a)) => a.iter().map(text).collect(),
        Some(v) => vec![text(v)],
    };
    all.iter().map(|s| s.replace('\0', "").trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// ExifTool output -> the plain text values the interface shows
pub fn to_values(t: &Tags) -> Values {
    let first = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|k| {
            let v = match t.get(*k)? {
                Value::Array(a) => a.first()?,
                v => v,
            };
            let s = text(v).trim().to_string();
            (!v.is_null() && !s.is_empty() && !s.bytes().all(|b| b == b'-')).then_some(s)
        })
    };
    let num = |keys: &[&str]| first(keys).and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite());
    let positive = |keys: &[&str]| num(keys).filter(|v| *v > 0.0);
    let mut v = Values::new();
    let mut set = |key: &'static str, value: Option<String>| {
        if let Some(value) = value.filter(|x| !x.is_empty()) {
            v.insert(key, value);
        }
    };

    set("make", first(&["IFD0:Make", "XMP-tiff:Make"]));
    set("model", first(&["IFD0:Model", "XMP-tiff:Model"]));
    set("lensMake", first(&["ExifIFD:LensMake", "XMP-exifEX:LensMake"]));
    set("lensModel", first(&["ExifIFD:LensModel", "XMP-exifEX:LensModel", "XMP-aux:Lens"]));
    set("focalLength", positive(&["ExifIFD:FocalLength", "XMP-exif:FocalLength"]).map(|x| f::trim(x, 2)));
    set("focal35", positive(&["ExifIFD:FocalLengthIn35mmFormat", "XMP-exif:FocalLengthIn35mmFormat"]).map(|x| f::trim(x, 0)));
    set("fNumber", positive(&["ExifIFD:FNumber", "XMP-exif:FNumber"]).map(|x| f::trim(x, 2)));
    set("exposureTime", positive(&["ExifIFD:ExposureTime", "XMP-exif:ExposureTime"]).map(f::format_exposure));
    set("iso", positive(&["ExifIFD:ISO", "IFD0:ISO", "XMP-exif:ISO"]).map(|x| f::trim(x, 0)));

    let when = first(&["MWG:DateTimeOriginal", "ExifIFD:DateTimeOriginal", "XMP-photoshop:DateCreated", "XMP-exif:DateTimeOriginal"]);
    if let Some((when, d)) = when.and_then(|w| f::parse_date(&w).map(|d| (w, d))) {
        set("date", Some(f::format_date(d)));
        // "+02:00" or "Z" at the end of the date itself, when there is no tag for it
        let tail = || if when.ends_with('Z') { Some("Z".to_string()) } else { when.get(when.len().saturating_sub(6)..).filter(|z| z.contains(':') && z.starts_with(['+', '-'])).map(String::from) };
        set("tz", first(&["ExifIFD:OffsetTimeOriginal"]).or_else(tail).and_then(|z| f::parse_tz(&z)));
    }

    if let (Some(lat), Some(lng)) = (num(&["Composite:GPSLatitude", "XMP-exif:GPSLatitude"]), num(&["Composite:GPSLongitude", "XMP-exif:GPSLongitude"]))
        && (lat != 0.0 || lng != 0.0)
    {
        set("gps", Some(f::format_gps(lat, lng)));
    }
    set("altitude", num(&["Composite:GPSAltitude", "GPS:GPSAltitude"]).map(|x| f::trim(x, 1)));
    set("sublocation", first(&["MWG:Location", "XMP-iptcCore:Location"]));
    set("city", first(&["MWG:City", "XMP-photoshop:City"]));
    set("state", first(&["MWG:State", "XMP-photoshop:State"]));
    set("country", first(&["MWG:Country", "XMP-photoshop:Country"]));

    set("title", first(&["XMP-dc:Title", "IPTC:ObjectName", "IFD0:XPTitle"]));
    set("caption", first(&["MWG:Description", "XMP-dc:Description", "IFD0:ImageDescription"]));
    set("keywords", Some(list(t.get("MWG:Keywords").or(t.get("XMP-dc:Subject"))).join(", ")));
    set("artist", Some(list(t.get("MWG:Creator").or(t.get("XMP-dc:Creator")).or(t.get("IFD0:Artist"))).join("; ")));
    set("copyright", first(&["MWG:Copyright", "IFD0:Copyright", "XMP-dc:Rights"]));
    v
}

fn shifted(date: &str, shift: &str) -> Option<String> {
    Some(f::format_date(f::parse_date(date)? + f::parse_shift(shift)?))
}

/// Edits (and what the file holds now) -> ExifTool tags. An empty text removes a tag.
/// EXIF and XMP are always written together, so programs that read only one of them agree.
pub fn to_tags(edits: &Values, now: &Values, raw: &Tags) -> Result<Vec<(String, String)>, String> {
    let mut t: Vec<(String, String)> = Vec::new();
    let mut put = |keys: &[&str], value: &str| t.extend(keys.iter().map(|k| (k.to_string(), value.to_string())));
    let edit = |k: &str| edits.get(k).map(String::as_str);
    let current = |k: &str| now.get(k).map_or("", String::as_str);

    let plain: [(&str, &[&str]); 14] = [
        ("make", &["EXIF:Make", "XMP-tiff:Make"]),
        ("model", &["EXIF:Model", "XMP-tiff:Model"]),
        ("lensMake", &["EXIF:LensMake", "XMP-exifEX:LensMake"]),
        ("lensModel", &["EXIF:LensModel", "XMP-exifEX:LensModel", "XMP-aux:Lens"]),
        ("focalLength", &["EXIF:FocalLength", "XMP-exif:FocalLength"]),
        ("focal35", &["EXIF:FocalLengthIn35mmFormat", "XMP-exif:FocalLengthIn35mmFormat"]),
        ("fNumber", &["EXIF:FNumber", "EXIF:ApertureValue", "XMP-exif:FNumber", "XMP-exif:ApertureValue"]),
        ("iso", &["EXIF:ISO", "XMP-exif:ISO"]),
        ("sublocation", &["MWG:Location"]),
        ("city", &["MWG:City"]),
        ("state", &["MWG:State"]),
        ("country", &["MWG:Country"]),
        ("caption", &["MWG:Description"]),
        ("copyright", &["MWG:Copyright"]),
    ];
    for (key, tags) in plain {
        if let Some(v) = edit(key) {
            put(tags, v);
        }
    }
    if let Some(v) = edit("exposureTime") {
        let seconds = f::parse_exposure(v).map(|x| x.to_string()).unwrap_or_default();
        put(&["EXIF:ExposureTime", "EXIF:ShutterSpeedValue", "XMP-exif:ExposureTime", "XMP-exif:ShutterSpeedValue"], &seconds);
    }

    let shift = edit("shift").filter(|s| !s.is_empty());
    if edit("date").is_some() || edit("tz").is_some() || shift.is_some() {
        let mut date = edit("date").unwrap_or(current("date")).to_string();
        let tz = edit("tz").unwrap_or(current("tz"));
        if let Some(shift) = shift {
            if date.is_empty() {
                return Err("There is no date in this photo to move".into());
            }
            date = shifted(&date, shift).ok_or("The time could not be moved by that much")?;
        }
        if date.is_empty() && !tz.is_empty() {
            return Err("A UTC offset needs a date to go with it".into());
        }
        let stamp = date.replace('-', ":").replace('T', " ");
        let has = !stamp.is_empty();
        let with = |s: String| if has { s } else { String::new() };
        put(&["EXIF:DateTimeOriginal", "EXIF:CreateDate"], &stamp);
        put(&["EXIF:OffsetTimeOriginal", "EXIF:OffsetTimeDigitized"], &with(tz.into()));
        put(&["EXIF:SubSecTimeOriginal", "EXIF:SubSecTimeDigitized", "XMP-exif:DateTimeOriginal", "XMP-exif:DateTimeDigitized"], "");
        put(&["XMP-photoshop:DateCreated", "XMP-xmp:CreateDate"], &with(format!("{stamp}{tz}")));
        if raw.contains_key("IPTC:DateCreated") {
            put(&["IPTC:DateCreated"], stamp.get(..10).unwrap_or(""));
            put(&["IPTC:TimeCreated"], &with(format!("{}{}", stamp.get(11..).unwrap_or(""), if tz.is_empty() { "+00:00" } else { tz })));
        }
    }

    match edit("gps") {
        Some("") => put(&["GPS:all", "XMP-exif:GPSLatitude", "XMP-exif:GPSLongitude", "XMP-exif:GPSAltitude", "XMP-exif:GPSAltitudeRef"], ""),
        Some(gps) => {
            let (lat, lng) = f::parse_gps(gps).ok_or("These coordinates could not be read")?;
            put(&["EXIF:GPSLatitude"], &lat.abs().to_string());
            put(&["EXIF:GPSLatitudeRef"], if lat < 0.0 { "S" } else { "N" });
            put(&["EXIF:GPSLongitude"], &lng.abs().to_string());
            put(&["EXIF:GPSLongitudeRef"], if lng < 0.0 { "W" } else { "E" });
            put(&["XMP-exif:GPSLatitude"], &lat.to_string());
            put(&["XMP-exif:GPSLongitude"], &lng.to_string());
        }
        None => {}
    }
    if let Some(a) = edit("altitude").filter(|a| !(a.is_empty() && edit("gps") == Some(""))) {
        put(&["EXIF:GPSAltitude", "XMP-exif:GPSAltitude"], a.trim_start_matches('-'));
        put(&["EXIF:GPSAltitudeRef", "XMP-exif:GPSAltitudeRef"], if a.is_empty() { "" } else if a.starts_with('-') { "1" } else { "0" });
    }

    if let Some(title) = edit("title") {
        put(&["XMP-dc:Title"], title);
        if raw.contains_key("IPTC:ObjectName") {
            put(&["IPTC:ObjectName"], title);
        }
        if raw.contains_key("IFD0:XPTitle") {
            put(&["EXIF:XPTitle"], title);
        }
    }
    let more = edit("addKeywords").unwrap_or("");
    if edit("keywords").is_some() || !more.is_empty() {
        let words = f::split_keywords(&format!("{},{more}", edit("keywords").unwrap_or(current("keywords"))));
        put(&["MWG:Keywords"], &words.join(SEP));
        if raw.contains_key("IFD0:XPKeywords") {
            put(&["EXIF:XPKeywords"], &words.join(";"));
        }
    }
    if let Some(artist) = edit("artist") {
        let names: Vec<&str> = artist.split(';').map(str::trim).filter(|s| !s.is_empty()).collect();
        put(&["MWG:Creator"], &names.join(SEP));
    }
    Ok(t)
}

/// The shooting details without a box of their own
fn extras(raw: &Tags) -> Vec<(String, String)> {
    let find = |name: &str| ["ExifIFD", "IFD0"].iter().find_map(|group| raw.get(&format!("{group}:{name}")));
    RAW_EXTRAS.iter().filter_map(|name| Some((format!("EXIF:{name}"), text(find(name)?)))).collect()
}

/// What the file should say once the edits are written
fn expected(edits: &Values, now: &Values) -> Values {
    let mut want = edits.clone();
    want.remove("shift");
    want.remove("addKeywords");
    let get = |k: &str| edits.get(k).or(now.get(k)).cloned().unwrap_or_default();
    if let Some(d) = edits.get("shift").and_then(|s| shifted(&get("date"), s)) {
        want.insert("date", d);
    }
    if let Some(more) = edits.get("addKeywords").filter(|m| !m.is_empty()) {
        want.insert("keywords", f::split_keywords(&format!("{},{more}", get("keywords"))).join(", "));
    }
    if want.get("date").is_some_and(String::is_empty) {
        want.remove("tz");
    }
    want
}
fn same(key: &str, a: &str, b: &str) -> bool {
    let lines = |s: &str| s.replace("\r\n", "\n").trim().to_string();
    match key {
        "caption" => lines(a) == lines(b),
        "gps" => match (f::parse_gps(a), f::parse_gps(b)) {
            (Some(p), Some(q)) => (p.0 - q.0).abs() < 3e-5 && (p.1 - q.1).abs() < 3e-5,
            _ => a == b,
        },
        "exposureTime" => match (f::parse_exposure(a), f::parse_exposure(b)) {
            (Some(p), Some(q)) => (p / q - 1.0).abs() < 0.02,
            _ => a == b,
        },
        _ => a == b,
    }
}

/// ExifTool repeats the path at the end of its messages, which the interface shows anyway
fn clean(message: &str, file: &Path) -> String {
    let path = file.to_string_lossy();
    let end = message.find(&format!(" - {path}")).unwrap_or(message.len());
    message[..end].trim().to_string()
}
fn why(e: &io::Error) -> String {
    match e.kind() {
        io::ErrorKind::NotFound => "The file is no longer there".into(),
        io::ErrorKind::PermissionDenied => "No permission to change this file".into(),
        _ => e.to_string(),
    }
}
fn millis(t: SystemTime) -> f64 {
    t.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs_f64() * 1000.0
}
fn time(ms: f64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs_f64(ms.max(0.0) / 1000.0)
}
// File names on Linux need not be valid text. Those are noted as bytes, so undo finds every photo again.
fn path_out(p: &Path) -> Value {
    p.to_str().map_or_else(|| json!(path_arg(p)), |s| json!(s))
}
fn path_in(v: &Value) -> Option<PathBuf> {
    #[cfg(unix)]
    if let Value::Array(a) = v {
        let bytes = a.iter().map(|b| b.as_u64().map(|b| b as u8)).collect::<Option<Vec<u8>>>()?;
        return Some(<std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(bytes).into());
    }
    v.as_str().map(PathBuf::from)
}
fn free_space(dir: &Path) -> Option<u64> {
    let info = gio::File::for_path(dir).query_filesystem_info(gio::FILE_ATTRIBUTE_FILESYSTEM_FREE, gio::Cancellable::NONE).ok()?;
    let free = info.attribute_uint64(gio::FILE_ATTRIBUTE_FILESYSTEM_FREE);
    (free > 0).then_some(free)
}

pub struct Engine {
    backups: PathBuf,
    pub tool: ExifTool,
    /// The MWG rules make ExifTool skip EXIF in unusual places, which is where Panasonic RAWs keep it
    pub raw_tool: ExifTool,
    busy: AtomicBool,
    pub done: AtomicUsize,
}
struct Busy<'a>(&'a AtomicBool);
impl Drop for Busy<'_> {
    fn drop(&mut self) {
        self.0.store(false, SeqCst);
    }
}

impl Engine {
    pub fn new(data: &Path, program: PathBuf) -> Self {
        // Without this folder there are no undo copies either, and then nothing gets written
        let home = if fs::create_dir_all(data).is_ok() { data.to_path_buf() } else { std::env::temp_dir() };
        Self {
            backups: data.join("undo"),
            tool: ExifTool::new(program.clone(), home.clone(), WORKERS, true),
            raw_tool: ExifTool::new(program, home, WORKERS, false),
            busy: AtomicBool::new(false),
            done: AtomicUsize::new(0),
        }
    }
    pub fn is_busy(&self) -> bool {
        self.busy.load(SeqCst)
    }
    fn begin(&self) -> Result<Busy<'_>, String> {
        if self.busy.swap(true, SeqCst) { Err("Still writing the previous changes".into()) } else { Ok(Busy(&self.busy)) }
    }

    fn ask(&self, tool: &ExifTool, file: &Path, args: &[&str]) -> Result<(Tags, Option<String>), String> {
        let mut all: Vec<Vec<u8>> = args.iter().map(|a| a.as_bytes().to_vec()).collect();
        all.extend([b"-json".to_vec(), path_arg(file)]);
        let answer = tool.run(&all)?;
        let error = answer.error().map(|e| clean(&e, file));
        match serde_json::from_slice::<Vec<Tags>>(&quoted(&answer.out)).ok().and_then(|v| v.into_iter().next()) {
            Some(tags) => Ok((tags, error)),
            None => Err(error.unwrap_or_else(|| "ExifTool gave no answer for this file".into())),
        }
    }
    pub fn read_tags(&self, file: &Path) -> Result<Tags, String> {
        let raw = is_raw(file);
        let tool = if raw { &self.raw_tool } else { &self.tool };
        let mut args = vec!["-n", "-a", "-G1", "-struct", "-EXIF:all", "-XMP:all", "-IPTC:all"];
        if !raw {
            args.push("-MWG:all");
        }
        args.extend(["-Composite:GPSLatitude", "-Composite:GPSLongitude", "-Composite:GPSAltitude"]);
        let (mut t, error) = self.ask(tool, file, &args)?;
        if let Some(e) = error.filter(|_| !t.keys().any(|k| k.contains(':'))) {
            return Err(e);
        }
        // Pentax, Panasonic and older cameras name the lens only in their private notes
        if raw && !t.contains_key("ExifIFD:LensModel") {
            let id = self.ask(tool, file, &["-LensID"])?.0.get("LensID").map(text).unwrap_or_default();
            let low = id.to_lowercase();
            let vague = low.contains("unknown") || low.starts_with("none") || low.starts_with("n/a") || low.split_whitespace().any(|w| w == "or");
            if !vague && id.chars().any(|c| !c.is_ascii_digit() && c != ' ') {
                t.insert("ExifIFD:LensModel".into(), Value::String(id));
            }
        }
        Ok(t)
    }
    pub fn read(&self, file: &Path) -> Photo {
        self.look_at(file).0
    }
    fn look_at(&self, file: &Path) -> (Photo, Tags) {
        let mut photo = Photo { path: file.into(), raw: is_raw(file), writable: is_writable(file), turn: 1, ..Photo::default() };
        let tags = self.read_tags(file).unwrap_or_else(|e| {
            photo.error = Some(e);
            Tags::default()
        });
        photo.turn = tags.get("IFD0:Orientation").and_then(|v| text(v).parse().ok()).filter(|n| (1..=8).contains(n)).unwrap_or(1);
        photo.values = to_values(&tags);
        (photo, tags)
    }

    /// Every photo in these files and folders, folders within folders included
    pub fn expand(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        find_files(paths, &|p| is_writable(p) || is_raw(p))
    }

    pub fn match_raws(&self, photos: &[PathBuf], folder: &Path) -> Vec<Match> {
        let index = matching::build_index(find_files(&[folder.into()], &is_raw));
        parallel(photos, |_, file| {
            let candidates = matching::candidates_for(file, &index);
            let mut choice = (candidates.len() == 1).then(|| candidates[0].clone());
            if candidates.len() > 1 && let Some(date) = self.read(file).values.get("date") {
                // Camera counters roll over, so names repeat. The capture date tells them apart if the export kept it.
                let mut hits = candidates.iter().filter(|c| self.read(c).values.get("date") == Some(date));
                if let (Some(hit), None) = (hits.next(), hits.next()) {
                    choice = Some(hit.clone());
                }
            }
            Match { path: file.clone(), candidates, choice }
        })
    }

    /// Copies what a RAW knows into its export
    pub fn restore(&self, pairs: &[(PathBuf, PathBuf)], mode: Mode) -> Result<Vec<Outcome>, String> {
        self.done.store(0, SeqCst);
        let jobs = parallel(pairs, |_, (file, from)| {
            let (target, (source, tags)) = (self.read(file), self.look_at(from));
            if let Some(e) = source.error {
                let name = from.file_name().unwrap_or_default().to_string_lossy();
                return Job { path: file.clone(), failed: Some(format!("Could not read {name}: {e}")), ..Job::default() };
            }
            let mut edits: Values = source.values.iter().filter(|(k, _)| mode == Mode::Replace || !target.values.contains_key(*k)).map(|(k, v)| (*k, v.clone())).collect();
            // An offset only makes sense next to the date it came with
            if edits.contains_key("tz") && !edits.contains_key("date") && target.values.get("date") != source.values.get("date") {
                edits.remove("tz");
            }
            let extras = if mode == Mode::Replace || !target.values.contains_key("exposureTime") { extras(&tags) } else { Vec::new() };
            Job { path: file.clone(), edits, extras, failed: None }
        });
        self.apply(&jobs)
    }

    pub fn apply(&self, jobs: &[Job]) -> Result<Vec<Outcome>, String> {
        let _busy = self.begin()?;
        self.done.store(0, SeqCst);
        let id = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_millis().to_string();
        let dir = self.backups.join(&id);
        let no_copies = |e: io::Error| format!("Undo copies could not be saved, so nothing was written: {e}");
        fs::create_dir_all(&dir).map_err(no_copies)?;
        let need: u64 = jobs.iter().filter_map(|j| fs::metadata(&j.path).ok()).map(|m| m.len()).sum();
        if free_space(&dir).is_some_and(|free| free < need + need / 10 + 50_000_000) {
            let _ = fs::remove_dir_all(&dir);
            return Err("Not enough disk space to keep undo copies, so nothing was written".into());
        }
        let items = Mutex::new(Vec::new());
        let results = parallel(jobs, |i, job| {
            let r = self.write_one(job, &dir.join(format!("{i}.{}", ext(&job.path))), &items);
            self.done.fetch_add(1, SeqCst);
            r
        });
        let items = items.into_inner().unwrap();
        if items.is_empty() {
            let _ = fs::remove_dir_all(&dir);
        } else {
            let batch = serde_json::to_vec_pretty(&json!({ "id": id, "items": items })).map_err(|e| e.to_string())?;
            fs::write(dir.join("batch.json"), batch).map_err(|e| format!("The photos were written, but undo will not work for them: {e}"))?;
            for old in self.batches().into_iter().skip(KEEP_BATCHES) {
                let _ = fs::remove_dir_all(self.backups.join(old));
            }
        }
        Ok(results)
    }

    fn write_one(&self, job: &Job, backup: &Path, items: &Mutex<Vec<Value>>) -> Outcome {
        let mut kept = false;
        let mut run = || -> Result<(Photo, Option<String>), String> {
            if let Some(e) = &job.failed {
                return Err(e.clone());
            }
            if !is_writable(&job.path) {
                return Err("This file type is read-only here".into());
            }
            // Through a link to the photo itself, so the link stays a link
            let file = fs::canonicalize(&job.path).map_err(|e| why(&e))?;
            let raw = self.read_tags(&file)?;
            let now = to_values(&raw);
            let tags = to_tags(&job.edits, &now, &raw)?;
            if tags.is_empty() && job.extras.is_empty() {
                return Ok((self.read(&job.path), None));
            }
            let before = fs::metadata(&file).map_err(|e| why(&e))?;
            if before.permissions().readonly() {
                return Err("This file is write-protected".into());
            }
            fs::copy(&file, backup).map_err(|e| format!("No undo copy could be made, so it was left as it is: {e}"))?;
            kept = true;

            let mut args: Vec<Vec<u8>> = ["-sep", SEP, "-api", "struct=2"].map(|a| a.as_bytes().to_vec()).into();
            let mut texts = Vec::new();
            for (n, (k, v)) in tags.iter().chain(&job.extras).enumerate() {
                if v.contains(['\r', '\n']) {
                    // A file is the one way to pass line breaks that every version of ExifTool leaves alone. The name is
                    // relative to its folder, because a % in a full path would be taken for a placeholder.
                    let text = backup.with_extension(format!("{n}.txt"));
                    fs::write(&text, v).map_err(|e| why(&e))?;
                    let (dir, name) = (backup.parent().and_then(Path::file_name).unwrap_or_default(), text.file_name().unwrap_or_default());
                    let arg = format!("-{k}<=undo/{}/{}", dir.to_string_lossy(), name.to_string_lossy()).into_bytes();
                    args.push(arg);
                    texts.push(text);
                } else {
                    args.push(format!("-{k}={v}").into_bytes());
                }
            }
            args.extend(["-n", "-overwrite_original"].map(|a| a.as_bytes().to_vec()));
            args.push(path_arg(&file));
            let answer = self.tool.run(&args);
            for text in texts {
                let _ = fs::remove_file(text);
            }
            let answer = answer?;
            if let Some(e) = answer.error() {
                return Err(clean(&e, &file));
            }
            let after = fs::metadata(&file).map_err(|e| why(&e))?;
            let stamp = |m: &fs::Metadata| m.modified().map(millis).unwrap_or(0.0);
            items.lock().unwrap().push(json!({
                "path": path_out(&job.path), "backup": path_out(backup), "size": after.len(), "mtimeMs": stamp(&after),
                "oldAtimeMs": before.accessed().map(millis).unwrap_or(0.0), "oldMtimeMs": stamp(&before),
            }));

            let photo = self.read(&job.path);
            let want = expected(&job.edits, &now);
            let lost: Vec<&str> = want.iter().filter(|(k, v)| !same(k, v, photo.values.get(*k).map_or("", String::as_str))).filter_map(|(k, _)| f::field(k).map(|x| x.label)).collect();
            if lost.is_empty() {
                return Ok((photo, None));
            }
            let because = answer.warnings().first().map(|w| format!(" ({})", clean(w, &file))).unwrap_or_default();
            Ok((photo, Some(format!("Written, but these did not stick: {}{because}", lost.join(", ")))))
        };
        match run() {
            Ok((photo, error)) => Outcome { path: job.path.clone(), photo: Some(photo), error },
            Err(e) => {
                let backup_path = path_out(backup);
                if kept && !items.lock().unwrap().iter().any(|x| x["backup"] == backup_path) {
                    let _ = fs::remove_file(backup);
                }
                Outcome { path: job.path.clone(), photo: None, error: Some(e) }
            }
        }
    }

    /// Newest first
    fn batches(&self) -> Vec<String> {
        let mut ids: Vec<u128> = fs::read_dir(&self.backups).into_iter().flatten().flatten().filter_map(|e| e.file_name().to_str()?.parse().ok()).collect();
        ids.sort_unstable_by(|a, b| b.cmp(a));
        ids.iter().map(u128::to_string).collect()
    }
    fn last_batch(&self) -> Option<(PathBuf, Vec<Value>)> {
        self.batches().into_iter().find_map(|id| {
            let dir = self.backups.join(id);
            let batch: Value = serde_json::from_slice(&fs::read(dir.join("batch.json")).ok()?).ok()?;
            Some((dir, batch["items"].as_array()?.clone()))
        })
    }
    /// How many photos the last write can be undone for
    pub fn undo_count(&self) -> usize {
        self.last_batch().map_or(0, |(_, items)| items.len())
    }
    pub fn undo(&self) -> Result<Undone, String> {
        let _busy = self.begin()?;
        let Some((dir, items)) = self.last_batch() else { return Ok(Undone::default()) };
        let mut out = Undone::default();
        let mut restored = Vec::new();
        for it in &items {
            let (Some(path), Some(backup)) = (path_in(&it["path"]), path_in(&it["backup"])) else { continue };
            let ms = |k: &str| it[k].as_f64().unwrap_or(0.0);
            let result = (|| -> io::Result<bool> {
                let now = fs::metadata(&path)?;
                // Never overwrite a file that something else has changed since
                if now.len() != it["size"].as_u64().unwrap_or(0) || (millis(now.modified()?) - ms("mtimeMs")).abs() > 2.0 {
                    return Ok(false);
                }
                fs::copy(&backup, &path)?;
                fs::File::options().write(true).open(&path)?.set_times(fs::FileTimes::new().set_accessed(time(ms("oldAtimeMs"))).set_modified(time(ms("oldMtimeMs"))))?;
                Ok(true)
            })();
            match result {
                Ok(true) => restored.push(path),
                Ok(false) => out.skipped.push((path, "Changed since, so it was left as it is".into())),
                Err(e) if e.kind() == io::ErrorKind::NotFound => out.skipped.push((path, "Moved or deleted since".into())),
                Err(e) => out.skipped.push((path, why(&e))),
            }
        }
        let _ = fs::remove_dir_all(dir);
        out.photos = parallel(&restored, |_, p| self.read(p));
        Ok(out)
    }
}

fn find_files(paths: &[PathBuf], accept: &dyn Fn(&Path) -> bool) -> Vec<PathBuf> {
    fn walk(dir: &Path, accept: &dyn Fn(&Path) -> bool, out: &mut Vec<PathBuf>) {
        let mut entries: Vec<_> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
        entries.sort_by_key(fs::DirEntry::file_name);
        for e in entries {
            let path = e.path();
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                if !e.file_name().to_string_lossy().starts_with(['$', '.']) {
                    walk(&path, accept, out);
                }
            } else if accept(&path) {
                out.push(path);
            }
        }
    }
    let mut out = Vec::new();
    for p in paths {
        match fs::metadata(p) {
            Ok(m) if m.is_dir() => walk(p, accept, &mut out),
            Ok(_) if accept(p) => out.push(p.clone()),
            _ => {}
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|p| seen.insert(p.clone()));
    out
}
