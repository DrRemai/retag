//! Packs the icons into the program.
use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=data");
    let out = Path::new(&std::env::var_os("OUT_DIR").expect("set by cargo")).join("retag.gresource");
    let done = Command::new("glib-compile-resources").args(["--sourcedir=data", "data/retag.gresource.xml", "--target"]).arg(out).status();
    assert!(done.is_ok_and(|s| s.success()), "glib-compile-resources, which comes with GLib, did not work");
}
