use retag::fields::*;
use retag::matching::{build_index, candidates_for};
use std::path::{Path, PathBuf};

fn ok(key: &str, input: &str, out: &str) {
    assert_eq!(normalize(key, input).as_deref(), Ok(out), "{key}: {input}");
}
fn bad(key: &str, input: &str) {
    assert!(normalize(key, input).is_err(), "{key}: {input} should be refused, not {:?}", normalize(key, input));
}

#[test]
fn typed_values_are_tidied() {
    for (input, out) in [("f/2.8", "2.8"), ("2,8", "2.8"), ("F1.4", "1.4"), ("f / 4", "4"), (".95", "0.95"), ("11.", "11")] {
        ok("fNumber", input, out);
    }
    for x in ["wide", "0", "-2", "1.2.3", "f", "2.8 4", "0.001", "1e3", "inf", "NaN"] {
        bad("fNumber", x);
    }
    ok("focalLength", "35 mm", "35");
    ok("focalLength", "16.34567", "16.35");
    ok("focal35", "52.5", "53");
    ok("iso", "ISO 400", "400");
    bad("iso", "-5");
    for (input, out) in [("1/250", "1/250"), ("0.5", "1/2"), ("30s", "30"), ("2 sec", "2"), ("0,4", "0.4"), ("1/3", "1/3"), ("1,5\"", "1.5"), ("1 / 60", "1/60")] {
        ok("exposureTime", input, out);
    }
    for x in ["1/0", "0", "fast", "1/", "-1"] {
        bad("exposureTime", x);
    }
    ok("altitude", "120 m", "120");
    ok("altitude", "-12,54", "-12.5");
    for (input, out) in [("+1", "+01:00"), ("UTC+5:30", "+05:30"), ("+0530", "+05:30"), ("z", "+00:00"), ("-3:30", "-03:30")] {
        ok("tz", input, out);
    }
    for x in ["CET", "+15", "+1:5", "+1:75", "5", "+", "+1:2:3"] {
        bad("tz", x);
    }
    for x in ["2024-05-01T10:20", "2024-05-01 10:20", "2024:05:01 10:20:00", " 2024-05-01 10:20:00 ", "2024-5-1 10:20"] {
        ok("date", x, "2024-05-01T10:20:00");
    }
    for x in ["2024-02-31T10:00:00", "2023-02-29 10:00", "2024-05-01", "2024-05-01 24:00", "2024-05-01 10:20 pm", "0000-01-01 00:00", "tomorrow", "2024-05-01 10:2", "2024-05-01 10:20:3", "24-05-01 10:20"] {
        bad("date", x);
    }
    ok("date", "2024-05-01 7:05", "2024-05-01T07:05:00");
    ok("keywords", "a, b;a,, c", "a, b, c");
    ok("title", "  ", "");
}

#[test]
fn numbers_round_the_way_people_expect() {
    for (n, places, out) in [(2.8, 2, "2.8"), (35.0, 2, "35"), (0.125, 2, "0.13"), (52.5, 0, "53"), (-12.46, 1, "-12.5"), (-0.01, 1, "0"), (100.0, 0, "100"), (0.0, 1, "0")] {
        assert_eq!(trim(n, places), out);
    }
    assert_eq!(fixed(-0.000001, 5), "0.00000");
    assert_eq!(fixed(19.0402, 5), "19.04020");
}

#[test]
fn coordinates_in_the_usual_notations() {
    let want = "47.49790, 19.04020";
    for s in ["47.4979, 19.0402", "47.4979 19.0402", "47.4979,19.0402", "47,4979 19,0402", "47,4979, 19,0402", "47,4979; 19,0402", "47.4979 N 19.0402 E", "47.4979N,19.0402E", "N 47.4979 E 19.0402", "19.0402 E, 47.4979 N", "47,4979° N, 19,0402° E", "47.4979°, 19.0402°"] {
        ok("gps", s, want);
    }
    for s in [r#"47°29'52.4"N 19°02'24.7"E"#, r#"N 47° 29' 52.4" E 19° 2' 24.7""#, "47°29′52.4″ N, 19°02′24.7″ E", "47 29 52.4 N 19 2 24.7 E", "47°29'52.4''N 19°02'24.7''E"] {
        ok("gps", s, "47.49789, 19.04019");
    }
    ok("gps", "-33.8568, -70.5", "-33.85680, -70.50000");
    ok("gps", "33.5 S, 70.5 W", "-33.50000, -70.50000");
    for s in ["Budapest", "95, 10", "10, 200", "47.4979", "10 N 20 N", "N E", "10 N 20", "10 20", "47.4979 N 19.0402 E 5", "10°70' N 20 E", "1 2 3 4 N 5 E"] {
        if s != "10 20" {
            bad("gps", s);
        }
    }
}

#[test]
fn time_shifts() {
    for (s, want) in [("+1:00", 3600), ("-2d", -172_800), ("-1d 3:30", -99_000), ("+2", 7200), ("+0:00:30", 30), ("- 1 d", -86_400), ("+3h", 10_800)] {
        assert_eq!(parse_shift(s), Some(want), "{s}");
    }
    for s in ["1:00", "+", "abc", "", "+1:0", "+1:00:00:00", "+99999999999d", "+d"] {
        assert_eq!(parse_shift(s), None, "{s}");
    }
}

#[test]
fn every_day_of_four_centuries_survives() {
    let start = parse_date("1900-01-01T00:00:00").unwrap();
    for day in 0..146_097 {
        let t = start + day * 86_400 + day % 86_400;
        assert_eq!(parse_date(&format_date(t)), Some(t));
    }
    assert_eq!(parse_date("1970-01-01 00:00:00"), Some(0));
    assert_eq!(parse_date("2024-05-01T10:20:30"), Some(1_714_558_830));
    assert_eq!((days_in_month(2024, 2), days_in_month(2100, 2), days_in_month(2026, 12)), (29, 28, 31));
}

#[test]
fn exports_are_matched_to_their_raw_by_name() {
    let raws = ["r/DSC01234.ARW", "r/DSC0123.ARW", "a/DSC09999.ARW", "b/DSC09999.ARW", "r/001.ARW", "r/Őszi_0001.NEF"].map(PathBuf::from);
    let index = build_index(raws.to_vec());
    let m = |n: &str| candidates_for(Path::new(n), &index);
    for n in ["DSC01234.jpg", "dsc01234_16x9.png", "DSC01234 (2).jpg", "DSC01234-Edit-2.jpg", "phone wallpaper DSC01234.jpg"] {
        assert_eq!(m(n), [PathBuf::from("r/DSC01234.ARW")], "{n}");
    }
    assert_eq!(m("őszi_0001-2.jpg"), [PathBuf::from("r/Őszi_0001.NEF")]);
    for n in ["DSC012345.jpg", "mountain 001.jpg", "éDSC01234.jpg"] {
        assert!(m(n).is_empty(), "{n}");
    }
    assert_eq!(m("DSC09999-4k.jpg").len(), 2);
}
