#!/bin/bash
# Builds Retag for Windows as a folder that runs without being installed, and a zip of it.
# Run it in the UCRT64 shell of MSYS2 (https://www.msys2.org), after: windows/setup.sh
set -euo pipefail
cd "$(dirname "$0")/.."
target=$(cygpath -u "${CARGO_TARGET_DIR:-$PWD/target}")
version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
out=$target/windows/Retag
rm -rf "$target/windows"
mkdir -p "$out"

cargo build --release --locked
cp "$target/release/retag.exe" "$out"

# ExifTool, with the Perl it needs. This package never changes once published, unlike the downloads on exiftool.org.
exiftool=13.69.0
sum=82b3e014ea91f697309ee4cd8a8918d8635b2b7869c7391246fe150741069e0aa9827ffa2fe2b07861d2cfbd1f4ec3d8b1b06cc72873f46925320d5429efd9e6
curl -sSfL -o "$target/exiftool.tgz" "https://registry.npmjs.org/exiftool-vendored.exe/-/exiftool-vendored.exe-$exiftool.tgz"
echo "$sum *$target/exiftool.tgz" | sha512sum --check --quiet
mkdir "$out/exiftool"
bsdtar -xf "$target/exiftool.tgz" -C "$out/exiftool" --strip-components 2 package/bin

# What GTK looks for while it runs: picture formats, encrypted connections, settings
pixbuf=lib/gdk-pixbuf-2.0/2.10.0
mkdir -p "$out/$pixbuf/loaders" "$out/lib/gio/modules" "$out/share/glib-2.0/schemas"
formats='jpeg|png|tiff|webp|heif|jxl'
for f in ${formats//|/ }; do
  cp "$MINGW_PREFIX/$pixbuf/loaders/libpixbufloader-$f.dll" "$out/$pixbuf/loaders"
done
awk -v RS= -v ORS='\n\n' "/libpixbufloader-($formats)\\.dll/" "$MINGW_PREFIX/$pixbuf/loaders.cache" > "$out/$pixbuf/loaders.cache"
cp "$MINGW_PREFIX/lib/gio/modules/libgiognutls.dll" "$out/lib/gio/modules"
cp "$MINGW_PREFIX"/share/glib-2.0/schemas/org.gtk.gtk4.Settings.*.xml "$out/share/glib-2.0/schemas"
# Passes photos on to a Retag that is already open, instead of opening another one
cp "$MINGW_PREFIX/bin/gdbus.exe" "$out"
glib-compile-schemas "$out/share/glib-2.0/schemas"
rm "$out"/share/glib-2.0/schemas/*.xml

# Every library these need, and those that they need in turn. What is not in MSYS2 belongs to Windows.
next=("$out"/*.exe "$out/$pixbuf"/loaders/*.dll "$out"/lib/gio/modules/*.dll)
while ((${#next[@]})); do
  mapfile -t names < <(objdump -p "${next[@]}" | sed -n 's/.*DLL Name: //p' | sort -u)
  next=()
  for name in "${names[@]}"; do
    if [[ -f $MINGW_PREFIX/bin/$name && ! -e $out/$name ]]; then
      cp "$MINGW_PREFIX/bin/$name" "$out"
      next+=("$out/$name")
    fi
  done
done

# The licences of all of it
mkdir -p "$out/licenses/rust"
cp ../LICENSE "$out/licenses/Retag.txt"
cp data/icons/LICENSE "$out/licenses/Material-Symbols.txt"
cp data/fonts/LICENSE "$out/licenses/Roboto-Flex.txt"
mapfile -t packages < <(cd "$out" && find . -name '*.dll' -not -path './exiftool/*' -printf "$MINGW_PREFIX/bin/%f\n$MINGW_PREFIX/$pixbuf/loaders/%f\n$MINGW_PREFIX/lib/gio/modules/%f\n" | xargs ls -d 2>/dev/null | xargs pacman -Qqo | sort -u)
((${#packages[@]})) || { echo 'The packages the libraries come from were not found'; exit 1; }
{
  echo 'Libraries from MSYS2 that come with Retag. Their source code: https://packages.msys2.org'
  echo
  LC_ALL=C pacman -Qi "${packages[@]}" | awk -F ' : ' '/^Name /{n=$2} /^Version /{v=$2} /^Licenses /{print n, v, "(" $2 ")"}'
  echo
  echo 'Libraries without a folder of their own here: see GPL-2.0.txt, LGPL-2.1.txt, LGPL-3.0.txt and p11-kit.txt. The GPL 3.0 is in Retag.txt.'
  echo 'The licence of x264 and x265 is GPL-2.0-or-later.'
  echo
  echo "ExifTool $exiftool by Phil Harvey: https://exiftool.org. Its licences are in the folder exiftool/exiftool_files."
} > "$out/licenses/Libraries.txt"
# These come without a text of their own, so theirs are in windows/licenses
without='gmp gnutls gst-plugins-bad-libs gst-plugins-base gstreamer libidn2 libx264 nettle p11-kit x265'
cp windows/licenses/* "$out/licenses"
for p in "${packages[@]}"; do
  name=${p#"$MINGW_PACKAGE_PREFIX"-}
  mapfile -t folders < <(pacman -Qlq "$p" | sed -n "s|^\($MINGW_PREFIX/share/licenses/[^/]*\)/..*|\1|p" | sort -u)
  if ((${#folders[@]})); then
    cp -r "${folders[@]}" "$out/licenses"
  elif [[ " $without " != *" $name "* ]]; then
    echo "$name has no licence text: add it to windows/licenses"
    exit 1
  fi
done
crates=$(cygpath -u "${CARGO_HOME:-$USERPROFILE/.cargo}")/registry/src
echo 'Rust crates that are part of Retag, with their licence and source code' > "$out/licenses/Crates.txt"
cargo tree --locked -e normal --prefix none --format '{p} ({l}) {r}' | sed 's/ (\*)$//; s/ (proc-macro)//' | grep -v '^retag ' | sort -u >> "$out/licenses/Crates.txt"
sed -n 's/^\([^ ]*\) v\([^ ]*\).*/\1-\2/p' "$out/licenses/Crates.txt" | while read -r crate; do
  for text in "$crates"/*/"$crate"/{LICENSE,license,COPYRIGHT,COPYING}*; do
    [[ ! -f $text ]] || cp "$text" "$out/licenses/rust/$crate-$(basename "$text")"
  done
done

cd "$target/windows"
bsdtar -a -cf "retag-$version-windows-x64.zip" Retag
du -sh Retag ./*.zip
