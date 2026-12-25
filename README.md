<img src="brand/icon.png" width="96" alt="">

# Retag

Puts the metadata back on your exported photos.

Exporting twice, say from Lightroom and then again from Photoshop for a different crop, often strips the camera, lens and date. Many cameras never record a place to begin with. Retag restores what was lost from the original RAW, and fills in the rest for a whole batch at once.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/retag-dark.png">
  <img src="docs/retag-light.png" alt="Retag with eight exported photos, two of them selected, and presets for camera, lens, place and credit">
</picture>

## What it does

- **Restores from RAW.** Finds the original by file name, so `DSC01234_16x9.jpg` gets its camera, lens, exposure and date back from `DSC01234.ARW`.
- **Presets** for cameras, lenses, places and credits. Save one from any photo that has the values.
- **Places** from a map, a search, coordinates, or a phone picture taken at the same spot.
- **Batch editing** of more than 20 fields, including moving the time when the camera clock was wrong.
- **Finds what is missing.** Show only the photos without a lens, a date, a place or any metadata, and sort by name or date taken.
- **A closer look.** Make the photos bigger with the slider, or press the space bar to see one large. RAW files show the preview stored inside them.
- **Careful with your files.** RAW files are never changed. Every photo is read again after writing to check that the values were saved, and the last three writes can be undone exactly.

## Files it works with

| | Formats |
| --- | --- |
| Reads and writes | JPEG, PNG, TIFF, WebP, PSD, HEIC, AVIF, JPEG XL |
| Reads only | RAW from Sony, Canon, Nikon, Fujifilm, Olympus / OM System, Panasonic, Leica, Pentax, Ricoh, Hasselblad, Phase One, Sigma, Samsung, GoPro and others, and DNG |

Restoring is tested with real RAW files from a Sony A7 III, Canon EOS R6 and 80D, Nikon Z 6, Fujifilm X-T30 II, Olympus E-M1 Mark III, Panasonic S5, Pentax K-3 and Ricoh GR III. Writing is tested with JPEG, PNG, TIFF, WebP and PSD. HEIC, AVIF and JPEG XL were tried by hand.

## Install

**Windows:** download the zip from [Releases](https://github.com/DrRemai/retag/releases), unpack all of it anywhere you like, and start `retag.exe` in the `Retag` folder. Nothing gets installed, and everything it needs is inside, ExifTool included. To remove Retag, delete the folder, and `%LOCALAPPDATA%\retag` with your presets and undo copies.

Retag is not signed yet, so Windows warns you the first time: choose *More info*, then *Run anyway*. With Smart App Control switched on, Windows blocks it without that choice.

On screens set to 125 or 150 %, Retag looks smaller than other programs, because GTK only knows whole steps there.

To build the folder yourself, install [MSYS2](https://www.msys2.org), open its UCRT64 window, go to the `gtk` folder of this repository and run the two lines below. They make `target/windows/Retag`.

```
windows/setup.sh
windows/package.sh
```

**Arch:** build and install the package in the `gtk/arch` folder. To remove it again: `sudo pacman -R retag`

```
cd gtk/arch
makepkg -si
```

**Ubuntu 24.04 and other distributions:** you need GTK 4.14, libshumate, libsoup 3, ExifTool and Rust 1.92 or newer. On Ubuntu:

```
sudo apt install libgtk-4-dev libshumate-dev libsoup-3.0-dev libimage-exiftool-perl
cd gtk
cargo run --release
```

**Mac:** there is no ready-made app, and only automatic tests have run there so far. To try it from source, with [Homebrew](https://brew.sh) and [Rust](https://rustup.rs):

```
brew install gtk4 libshumate libsoup exiftool webp-pixbuf-loader adwaita-icon-theme
cd gtk
cargo run --release
```

## Keys

| Key | |
| --- | --- |
| Ctrl+O, Ctrl+Shift+O | Add photos, add a folder |
| Space or Enter | Show a photo large, and go back |
| Left, Right | Previous and next photo in the large view |
| Ctrl+A, Ctrl+Shift+A | Select all, select none |
| Delete | Take photos off the list. The files stay. |
| Ctrl+S | Write |
| Escape in a field | Undo the change |
| Ctrl+Delete in a field | Remove the value from the photos |

## Make it yours

The button at the top right switches between light, dark and the same as the system. You can also change every colour, the shapes and the font: see [Colours, shapes and fonts](docs/colours.md).

## Privacy

Everything happens on your computer. Only the map goes online: OpenStreetMap receives the areas you view, the places you search for, and the coordinates of a spot when you ask for its city name. Photos are never sent anywhere.

Presets, settings and undo copies are kept in `~/.local/share/retag` on Linux and in `%LOCALAPPDATA%\retag` on Windows. The menu behind the logo opens that folder. To use another one, set `RETAG_DATA`.

## Development

Retag is written in Rust with GTK 4. In the `gtk` folder:

```
cargo test
```

The window test needs a display. On Linux without one, use `xvfb-run -a -s "-screen 0 1400x900x24" cargo test`. On Windows, `windows/test.sh` tests the finished folder.

| Setting | |
| --- | --- |
| `RETAG_SAMPLES=<folder>` | Tests restoring with your own RAW files. [raw.pixls.us](https://raw.pixls.us) has public-domain ones. |
| `RETAG_PICTURES=<folder>` | Tests previews and writing with copies of your own photos |
| `RETAG_ONLINE=1` | Includes the map |
| `RETAG_SHOTS=<folder>` | Saves a picture of each step of the window test |
| `RETAG_EXIFTOOL=<file>` | Uses this ExifTool, in case yours is in an unusual place |

## Built with

[ExifTool](https://exiftool.org) by Phil Harvey, [GTK](https://www.gtk.org), [gtk-rs](https://gtk-rs.org), [libshumate](https://gitlab.gnome.org/GNOME/libshumate), [OpenStreetMap](https://www.openstreetmap.org/copyright), and [Material Symbols](https://fonts.google.com/icons) and Roboto Flex by Google. The photos in the screenshots are public-domain samples from raw.pixls.us.

## Licence

Copyright © 2026 DrRemai

Retag is free software. You may use, change and share it under the terms of the [GNU General Public License](LICENSE), version 3 or any later version. If you pass on a changed version, its source must stay open under the same licence. It comes without any warranty.

The parts it is built with keep their own licences, including the icons (Apache 2.0) and the font (SIL Open Font License). The Windows folder lists them all in `licenses`, with their texts.
