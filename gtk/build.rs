//! Packs the icons into the program.
use std::path::Path;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=data");
    let out = Path::new(&std::env::var_os("OUT_DIR").expect("set by cargo")).join("retag.gresource");
    let done = Command::new("glib-compile-resources").args(["--sourcedir=data", "data/retag.gresource.xml", "--target"]).arg(out).status();
    assert!(done.is_ok_and(|s| s.success()), "glib-compile-resources, which comes with GLib, did not work");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        describe();
    }
}

/// The icon and the details that Windows shows for the file
fn describe() {
    let set = |name: &str| std::env::var(name).unwrap_or_default();
    let (out, version) = (std::path::PathBuf::from(set("OUT_DIR")), set("CARGO_PKG_VERSION"));
    let number = ["MAJOR", "MINOR", "PATCH"].map(|part| set(&format!("CARGO_PKG_VERSION_{part}"))).join(",");
    let icon = Path::new(&set("CARGO_MANIFEST_DIR")).join("../brand/icon.ico");
    println!("cargo:rerun-if-changed={}", icon.display());
    let text = format!(
        r#"1 ICON "{}"
1 VERSIONINFO
FILEVERSION {number},0
PRODUCTVERSION {number},0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "CompanyName", "DrRemai"
      VALUE "FileDescription", "Retag"
      VALUE "FileVersion", "{version}"
      VALUE "LegalCopyright", "\xA9 2026 DrRemai. GPL-3.0-or-later."
      VALUE "OriginalFilename", "retag.exe"
      VALUE "ProductName", "Retag"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#,
        icon.display().to_string().replace('\\', "/")
    );
    let (script, object) = (out.join("retag.rc"), out.join("retag-rc.o"));
    std::fs::write(&script, text).expect("OUT_DIR can be written to");
    let done = Command::new("windres").arg(&script).arg(&object).status();
    assert!(done.is_ok_and(|s| s.success()), "windres, which comes with GCC, did not work");
    println!("cargo:rustc-link-arg-bins={}", object.display());
}
