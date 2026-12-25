# Retag for Linux

The GTK4 version of Retag, written in Rust. It does the same as [the current app](../README.md), looks the same, and lets you change every colour. It is new and still being tried out.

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

The button at the top right switches between light, dark and the same as the system.

For your own colours, create `~/.config/retag/style.css`. Retag picks up changes as soon as you save the file. This recolours the whole app:

```css
@define-color retag_primary #c6a0f6;
@define-color retag_on_primary #24273a;
@define-color retag_secondary_container #494d64;
@define-color retag_on_secondary_container #f4dbd6;
@define-color retag_surface #24273a;
@define-color retag_surface_container #1e2030;
@define-color retag_surface_container_high #363a4f;
@define-color retag_surface_container_highest #494d64;
@define-color retag_on_surface #cad3f5;
@define-color retag_on_surface_variant #a5adcb;
@define-color retag_outline #8087a2;
@define-color retag_outline_variant #494d64;
```

To follow your GTK theme instead:

```css
@define-color retag_primary @theme_selected_bg_color;
@define-color retag_on_primary @theme_selected_fg_color;
@define-color retag_secondary_container mix(@theme_base_color, @theme_selected_bg_color, 0.25);
@define-color retag_on_secondary_container @theme_text_color;
@define-color retag_surface @theme_base_color;
@define-color retag_surface_container @theme_bg_color;
@define-color retag_surface_container_high @theme_bg_color;
@define-color retag_surface_container_highest mix(@theme_bg_color, @theme_fg_color, 0.1);
@define-color retag_on_surface @theme_text_color;
@define-color retag_on_surface_variant mix(@theme_text_color, @theme_base_color, 0.25);
@define-color retag_outline mix(@theme_text_color, @theme_base_color, 0.45);
@define-color retag_outline_variant @borders;
```

| Colour | Used for |
| --- | --- |
| `retag_primary`, `retag_on_primary` | Main buttons, changed values, ticks, and the text on them |
| `retag_secondary_container`, `retag_on_secondary_container` | Selected photos and presets, softer buttons |
| `retag_surface` | The photo list and the values |
| `retag_surface_container` | The window around them |
| `retag_surface_container_high`, `retag_surface_container_highest` | Dialogs, menus |
| `retag_on_surface`, `retag_on_surface_variant` | Text, and quieter text and icons |
| `retag_outline`, `retag_outline_variant` | Outlines of fields, dividing lines |
| `retag_tertiary` | The keyboard outline and the pin on the map |
| `retag_error`, `retag_error_container`, `retag_on_error_container` | Wrong values and failures |
| `retag_inverse_surface`, `retag_inverse_on_surface`, `retag_inverse_primary` | Messages at the bottom left, tooltips |

Shapes and fonts work the same way. Start each rule with `.retag`, so that it leaves other windows alone:

```css
.retag { font-family: "DejaVu Sans"; }
.retag .pane, .retag .dialog { border-radius: 8px; }
```

| Selector | |
| --- | --- |
| `.topbar` | The bar at the top |
| `.pane` | The two large areas |
| `.photos` | The grid of photos. `child:selected` is a selected one. |
| `retag-photo` | One photo with its texts |
| `.chip` | A preset. `:checked` when it is in use. |
| `.field` | One field. `.edited` means it has a change that is not written yet, `.invalid` that the value is wrong. |
| `.btn` | A button with text: `.filled`, `.tonal` or `.text` |
| `.iconbtn` | A button with only an icon |
| `.dialog` | A dialog. The large view is `.viewer`. |
| `.snackbar` | The message at the bottom left |

`GTK_DEBUG=interactive retag` opens GTK's inspector, where you can try rules out live. Rules in `~/.config/gtk-4.0/gtk.css` do not change Retag, but the colour names above work there too.

## Where things are

Presets, settings and undo copies are in `~/.local/share/retag`. To use another folder, set `RETAG_DATA`.

ExifTool is found by itself. If yours is in an unusual place, set `RETAG_EXIFTOOL` to its path.

## Development

```
cargo test
```

The window test needs a display. Without one, use `xvfb-run -a -s "-screen 0 1400x900x24" cargo test`. `RETAG_SHOTS=<folder>` saves a picture of each step, `RETAG_ONLINE=1` includes the map, and `RETAG_SAMPLES=<folder>` includes your own RAW files.
