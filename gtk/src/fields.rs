//! What the app can show and change. Every value is held as the plain text a person would type:
//! "2.8", "1/250", "47.49790, 19.04020".
use std::collections::BTreeMap;

/// Field key -> text. In a set of edits, an empty text means "remove this field".
pub type Values = BTreeMap<&'static str, String>;

pub struct Group {
    pub id: &'static str,
    pub label: &'static str,
}
pub const GROUPS: [Group; 7] = [
    Group { id: "camera", label: "Camera" },
    Group { id: "lens", label: "Lens" },
    Group { id: "exposure", label: "Exposure" },
    Group { id: "date", label: "Date and time" },
    Group { id: "place", label: "Place" },
    Group { id: "about", label: "Description" },
    Group { id: "credit", label: "Credit" },
];

#[derive(Debug)]
pub struct Field {
    pub key: &'static str,
    pub group: &'static str,
    pub label: &'static str,
    pub hint: &'static str,
    pub wide: bool,
    /// Changes what is there instead of being a value of its own
    pub action: bool,
}
const fn f(key: &'static str, group: &'static str, label: &'static str, hint: &'static str) -> Field {
    Field { key, group, label, hint, wide: false, action: false }
}
const fn wide(field: Field) -> Field {
    Field { wide: true, ..field }
}
const fn action(field: Field) -> Field {
    Field { action: true, ..field }
}
// Hints say "e.g." so an empty field never looks as if the photo already had that value
pub const FIELDS: [Field; 24] = [
    f("make", "camera", "Make", ""),
    f("model", "camera", "Model", ""),
    wide(f("lensModel", "lens", "Lens", "")),
    wide(f("lensMake", "lens", "Lens make", "")),
    f("focalLength", "lens", "Focal length (mm)", "e.g. 35"),
    f("focal35", "lens", "35mm equivalent", "e.g. 35"),
    f("fNumber", "exposure", "Aperture", "e.g. f/2.8"),
    f("exposureTime", "exposure", "Shutter (s)", "e.g. 1/250"),
    f("iso", "exposure", "ISO", "e.g. 100"),
    wide(f("date", "date", "Taken on", "e.g. 2026-08-14 18:42:07")),
    f("tz", "date", "UTC offset", "e.g. +01:00"),
    action(f("shift", "date", "Move time by", "e.g. +1:00 or -2d")),
    wide(f("gps", "place", "Coordinates", "e.g. 47.4979, 19.0402")),
    f("altitude", "place", "Altitude (m)", "e.g. 120"),
    f("sublocation", "place", "Spot", ""),
    f("city", "place", "City", ""),
    f("state", "place", "Region", ""),
    f("country", "place", "Country", ""),
    wide(f("title", "about", "Title", "")),
    wide(f("caption", "about", "Caption", "")),
    wide(f("keywords", "about", "Keywords", "Separate with commas")),
    action(wide(f("addKeywords", "about", "Add keywords, keeping existing ones", "Separate with commas"))),
    wide(f("artist", "credit", "Photographer", "")),
    wide(f("copyright", "credit", "Copyright", "")),
];
pub fn field(key: &str) -> Option<&'static Field> {
    FIELDS.iter().find(|f| f.key == key)
}
pub fn group_label(id: &str) -> &'static str {
    GROUPS.iter().find(|g| g.id == id).map_or("", |g| g.label)
}

/* ---------- Numbers ---------- */

/// Plain digits with one decimal sign and an optional sign in front
fn strict(s: &str, decimal: char) -> Option<f64> {
    let digits = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (int, frac) = digits.split_once(decimal).unwrap_or((digits, ""));
    let all_digits = |x: &str| x.bytes().all(|b| b.is_ascii_digit());
    if int.len() + frac.len() == 0 || !all_digits(int) || !all_digits(frac) {
        return None;
    }
    let v: f64 = format!("0{int}.{frac}0").parse().ok()?;
    Some(if s.starts_with('-') { -v } else { v })
}
/// A number as people type it, with a point or a comma
pub fn number(s: &str) -> Option<f64> {
    strict(&s.trim().replacen(',', ".", 1), '.')
}

/// Fixed decimals, with halves rounded away from zero as people expect
pub fn fixed(n: f64, places: usize) -> String {
    if !n.is_finite() || n.abs() > 1e15 {
        return n.to_string();
    }
    let exact = format!("{:.*}", places + 30, n.abs());
    let (int, frac) = exact.split_once('.').expect("decimals were asked for");
    let mut scaled: u128 = format!("{int}{}", &frac[..places]).parse().expect("only digits");
    if frac.as_bytes()[places] >= b'5' {
        scaled += 1;
    }
    let text = format!("{scaled:0>width$}", width = places + 1);
    let (int, frac) = text.split_at(text.len() - places);
    let sign = if n < 0.0 && scaled > 0 { "-" } else { "" };
    if places == 0 { format!("{sign}{int}") } else { format!("{sign}{int}.{frac}") }
}
/// As short as possible, with at most this many decimals
pub fn trim(n: f64, places: usize) -> String {
    let s = fixed(n, places);
    if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_string() } else { s }
}

fn without_suffix<'a>(s: &'a str, suffixes: &[&str]) -> &'a str {
    for x in suffixes {
        if s.len() >= x.len() && s.is_char_boundary(s.len() - x.len()) && s[s.len() - x.len()..].eq_ignore_ascii_case(x) {
            return s[..s.len() - x.len()].trim_end();
        }
    }
    s
}
fn without_prefix<'a>(s: &'a str, prefix: &str) -> &'a str {
    match s.get(..prefix.len()) {
        Some(p) if p.eq_ignore_ascii_case(prefix) => s[prefix.len()..].trim_start(),
        _ => s,
    }
}

pub fn parse_exposure(s: &str) -> Option<f64> {
    let t = without_suffix(s.trim(), &["sec", "s", "\""]);
    let v = match t.split_once('/') {
        Some((a, b)) => number(a)? / number(b)?,
        None => number(t)?,
    };
    v.is_finite().then_some(v)
}
pub fn format_exposure(sec: f64) -> String {
    if sec < 1.0 {
        let n = 1.0 / sec;
        if (n - n.round()).abs() < 0.02 * n {
            return format!("1/{}", n.round());
        }
    }
    trim(sec, 4)
}

/* ---------- Coordinates ---------- */

/// Accepts "47.4979, 19.0402", "47,4979 19,0402", "47.4979 N 19.0402 E" and degrees/minutes/seconds.
pub fn parse_gps(s: &str) -> Option<(f64, f64)> {
    let text = s.trim();
    let (lat, lng) = if text.chars().any(|c| "NSEWnsew".contains(c)) {
        with_directions(text)?
    } else {
        plain_pair(&text.replace('°', ""))?
    };
    (lat.abs() <= 90.0 && lng.abs() <= 180.0).then_some((lat, lng))
}

fn plain_pair(text: &str) -> Option<(f64, f64)> {
    let numeric = |c: char| c.is_ascii_digit() || "+-.".contains(c);
    // 47.4979, 19.0402
    let end = text.find(|c| !numeric(c)).unwrap_or(text.len());
    let rest = text[end..].trim_start();
    let rest = rest.strip_prefix([',', ';']).unwrap_or(rest).trim_start();
    if end < text.len() && let (Some(a), Some(b)) = (strict(&text[..end], '.'), strict(rest, '.')) {
        return Some((a, b));
    }
    // 47,4979 19,0402
    let (a, b) = text.split_once(';').or_else(|| text.split_once(char::is_whitespace))?;
    let a = a.trim();
    Some((strict(a.strip_suffix(',').unwrap_or(a), ',')?, strict(b.trim(), ',')?))
}

fn with_directions(text: &str) -> Option<(f64, f64)> {
    #[derive(Clone, Copy, PartialEq)]
    enum T {
        Number(f64),
        Mark(usize), // 0 degrees, 1 minutes, 2 seconds
        Direction(char),
    }
    let text = text.replace("''", "\"").replace("′′", "\"");
    let mut tokens = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '0'..='9' => {
                let mut end = i + 1;
                let mut decimal = false;
                while let Some(&(j, d)) = chars.peek() {
                    let next_is_digit = text[j + d.len_utf8()..].starts_with(|x: char| x.is_ascii_digit());
                    if d.is_ascii_digit() || (!decimal && ".,".contains(d) && next_is_digit) {
                        decimal |= !d.is_ascii_digit();
                        end = j + d.len_utf8();
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(T::Number(number(&text[i..end])?));
            }
            '°' => tokens.push(T::Mark(0)),
            '\'' | '′' => tokens.push(T::Mark(1)),
            '"' | '″' => tokens.push(T::Mark(2)),
            c if "NSEWnsew".contains(c) => tokens.push(T::Direction(c.to_ascii_uppercase())),
            c if c.is_whitespace() || ",;".contains(c) => {}
            _ => return None,
        }
    }
    // "N 47.5 E 19.0" rather than "47.5 N 19.0 E"
    if matches!(tokens.first(), Some(T::Direction(_))) {
        let mut turned = Vec::new();
        for part in tokens.chunk_by(|_, b| !matches!(b, T::Direction(_))) {
            turned.extend_from_slice(&part[1..]);
            turned.push(part[0]);
        }
        tokens = turned;
    }
    let mut parts = Vec::new();
    let mut amount = [None; 3];
    let mut slot = 0;
    for (i, t) in tokens.iter().enumerate() {
        match *t {
            T::Number(v) => {
                let at = if let Some(T::Mark(m)) = tokens.get(i + 1) { *m } else { slot };
                if at < slot || at > 2 || (at > 0 && v >= 60.0) {
                    return None;
                }
                amount[at] = Some(v);
                slot = at + 1;
            }
            T::Mark(_) => {}
            T::Direction(d) => {
                let v = amount[0]? + amount[1].unwrap_or(0.0) / 60.0 + amount[2].unwrap_or(0.0) / 3600.0;
                parts.push((d, if "SW".contains(d) { -v } else { v }));
                (amount, slot) = ([None; 3], 0);
            }
        }
    }
    if slot != 0 {
        return None;
    }
    match parts[..] {
        [('N' | 'S', lat), ('E' | 'W', lng)] | [('E' | 'W', lng), ('N' | 'S', lat)] => Some((lat, lng)),
        _ => None,
    }
}
pub fn format_gps(lat: f64, lng: f64) -> String {
    format!("{}, {}", fixed(lat, 5), fixed(lng, 5))
}

/* ---------- Dates ---------- */
// The time on the camera's clock, as seconds since 1970, so the computer's own time zone never interferes

fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + z.div_euclid(146_097) * 400 + i64::from(m <= 2), m, doy - (153 * mp + 2) / 5 + 1)
}
pub fn days_in_month(y: i64, m: i64) -> i64 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    days_from_civil(ny, nm, 1) - days_from_civil(y, m, 1)
}

/// Reads the date and time at the start of a text, and returns what follows it as well
fn read_date(s: &str) -> Option<(i64, &str)> {
    let mut rest = s.trim();
    let mut part = |before: &str, least: usize, most: usize| -> Option<i64> {
        let t = if before.is_empty() { rest } else { rest.strip_prefix(|c| before.contains(c))? };
        let n = t.bytes().take(most).take_while(u8::is_ascii_digit).count();
        if n < least {
            return None;
        }
        rest = &t[n..];
        t[..n].parse().ok()
    };
    let (y, mo, d) = (part("", 4, 4)?, part("-:", 1, 2)?, part("-:", 1, 2)?);
    let (h, mi) = (part("T ", 1, 2)?, part(":", 2, 2)?);
    let sec = part(":", 2, 2).unwrap_or(0);
    if y < 1 || !(1..=12).contains(&mo) || d < 1 || d > days_in_month(y, mo) || h > 23 || mi > 59 || sec > 59 {
        return None;
    }
    Some((days_from_civil(y, mo, d) * 86_400 + h * 3600 + mi * 60 + sec, rest))
}
pub fn parse_date(s: &str) -> Option<i64> {
    read_date(s).map(|(t, _)| t)
}
pub fn format_date(t: i64) -> String {
    let (y, m, d) = civil_from_days(t.div_euclid(86_400));
    let s = t.rem_euclid(86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

pub fn parse_tz(s: &str) -> Option<String> {
    let t = s.trim();
    if ["z", "utc", "0", "+0"].iter().any(|x| t.eq_ignore_ascii_case(x)) {
        return Some("+00:00".into());
    }
    let t = without_prefix(t, "utc");
    let sign = t.chars().next().filter(|c| "+-".contains(*c))?;
    let rest = &t[1..];
    if !rest.bytes().all(|b| b.is_ascii_digit() || b == b':') {
        return None;
    }
    let (h, m) = match rest.split_once(':') {
        Some((h, m)) if m.len() == 2 => (h, m),
        Some(_) => return None,
        None if rest.len() > 2 => rest.split_at(rest.len() - 2),
        None => (rest, "00"),
    };
    let (hours, minutes): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h.len() <= 2 && hours <= 14 && minutes <= 59).then(|| format!("{sign}{hours:02}:{minutes:02}"))
}

/// "+1:00", "-0:30:15", "+2d", "-1d 3:00" -> seconds
pub fn parse_shift(s: &str) -> Option<i64> {
    let s = s.trim().to_ascii_lowercase();
    let (sign, rest) = match s.chars().next()? {
        '+' => (1, s[1..].trim()),
        '-' => (-1, s[1..].trim()),
        _ => return None,
    };
    let whole = |t: &str| -> Option<i64> { (!t.is_empty() && t.len() <= 6 && t.bytes().all(|b| b.is_ascii_digit())).then(|| t.parse().ok())? };
    let (days, time) = match rest.split_once('d') {
        Some((d, t)) => (whole(d.trim())?, t.trim()),
        None => (0, rest),
    };
    let time = time.strip_suffix('h').map_or(time, str::trim_end);
    if time.is_empty() {
        return rest.contains('d').then_some(sign * days * 86_400);
    }
    let mut seconds = 0;
    for (i, p) in time.split(':').enumerate() {
        if i > 2 || (i > 0 && p.len() != 2) {
            return None;
        }
        seconds += whole(p)? * [3600, 60, 1][i];
    }
    Some(sign * (days * 86_400 + seconds))
}

pub fn split_keywords(s: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for k in s.split([',', ';', '\n']).map(str::trim) {
        if !k.is_empty() && !out.iter().any(|x| x == k) {
            out.push(k.into());
        }
    }
    out
}

/* ---------- Tidying ---------- */

/// Tidies what was typed, or says what is wrong with it
pub fn normalize(key: &str, raw: &str) -> Result<String, &'static str> {
    let s = raw.trim();
    if s.is_empty() {
        return Ok(String::new());
    }
    let positive = |v: Option<f64>, places: usize, problem| v.map(|v| trim(v, places)).filter(|t| t != "0" && !t.starts_with('-')).ok_or(problem);
    match key {
        "fNumber" => positive(number(without_prefix(without_prefix(s, "f"), "/")), 2, "Use a number like 2.8"),
        "focalLength" => positive(number(without_suffix(s, &["mm"])), 2, "Use a number like 35"),
        "focal35" => positive(number(without_suffix(s, &["mm"])), 0, "Use a number like 35"),
        "iso" => positive(number(without_prefix(s, "iso")), 0, "Use a number like 400"),
        "exposureTime" => parse_exposure(s).filter(|v| *v > 0.0).map(format_exposure).filter(|t| t != "0").ok_or("Use 1/250 or 0.5"),
        "altitude" => number(without_suffix(s, &["m"])).map(|v| trim(v, 1)).ok_or("Use metres, like 120"),
        "gps" => parse_gps(s).map(|(a, b)| format_gps(a, b)).ok_or("Use latitude, longitude, like 47.4979, 19.0402"),
        "date" => read_date(s).filter(|(_, rest)| rest.is_empty()).map(|(t, _)| format_date(t)).ok_or("Use a full date and time, like 2026-08-14 18:42:07"),
        "tz" => parse_tz(s).ok_or("Use +01:00"),
        "shift" => parse_shift(s).map(|_| s.to_string()).ok_or("Start with + or -, like +1:00 or -2d"),
        "keywords" | "addKeywords" => Ok(split_keywords(s).join(", ")),
        _ => Ok(s.to_string()),
    }
}
/// The way a value is shown in its box
pub fn shown(key: &str, value: &str) -> String {
    if key == "date" { value.replacen('T', " ", 1) } else { value.to_string() }
}
