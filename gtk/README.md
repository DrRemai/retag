# Retag for Linux

The GTK4 version of Retag, written in Rust. It does the same as [the current app](../README.md) and follows your GTK theme. It is new and still being tried out.

## Install

**Arch:** clone the repository, then build and install the package.

```
cd retag/gtk/arch
makepkg -si
```

To remove it again: `sudo pacman -R retag`

**Ubuntu 24.04 and other distributions:** you need GTK 4.14, libshumate, libsoup 3, ExifTool and Rust 1.92 or newer. On Ubuntu:

```
sudo apt install libgtk-4-dev libshumate-dev libsoup-3.0-dev libimage-exiftool-perl
cd retag/gtk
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

Retag has no colours of its own. It uses your GTK theme, and rules in `~/.config/gtk-4.0/gtk.css` win over everything. This recolours the whole app:

```css
@define-color bg #24273a;
@define-color raised #363a4f;
@define-color text #cad3f5;
@define-color accent #c6a0f6;

window, popover > contents { background: @bg; color: @text; }
headerbar { background: shade(@bg, 0.85); color: @text; }
button, entry { background: @raised; color: @text; border-color: @raised; box-shadow: none; text-shadow: none; }
button.flat, windowcontrols button { background: none; border-color: transparent; }
button.suggested-action, button:checked { background: @accent; color: @bg; }

.retag-photos > child:selected { background: alpha(@accent, 0.35); color: @text; }
.retag-badge { background: @accent; color: @bg; }
.retag-pin { color: @accent; }
```

Parts of the window you can address:

| Selector | |
| --- | --- |
| `.retag-photos` | The grid of photos. `child:selected` is a selected one. |
| `retag-photo` | One photo with its texts. `.name` is the file name, `.complete` the line that nothing is missing. |
| `.retag-panel` | The values on the right |
| `.retag-presets` | The row of presets |
| `.retag-field` | One field. `.changed` means it has a change that is not written yet. |
| `.retag-badge` | The number of changes in a section |
| `.retag-large` | The large view |
| `.retag-pin` | The pin on the map |

`GTK_DEBUG=interactive retag` opens GTK's inspector, where you can try rules out live.

## Where things are

Presets, settings and undo copies are in `~/.local/share/retag`. To use another folder, set `RETAG_DATA`.

ExifTool is found by itself. If yours is in an unusual place, set `RETAG_EXIFTOOL` to its path.

## Development

```
cargo test
```

The window test needs a display. Without one, use `xvfb-run -a cargo test`. `RETAG_SHOTS=<folder>` saves a picture of each step, `RETAG_ONLINE=1` includes the map, and `RETAG_SAMPLES=<folder>` includes your own RAW files.
