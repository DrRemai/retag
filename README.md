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

Restoring is tested with real RAW files from a Sony A7 III, Canon EOS R6 and 80D, Nikon Z 6, Fujifilm X-T30 II, Olympus E-M1 Mark III, Panasonic S5, Pentax K-3 and Ricoh GR III. Writing is tested with JPEG, PNG, TIFF, WebP and PSD. The other formats rely on ExifTool's support and have not been tried here yet.

## Start it

You need [Node.js](https://nodejs.org) 22.15 or newer. Mac and Linux also need Perl, which most of them already have.

- **Windows:** double-click `Retag.cmd`
- **Mac and Linux:** run `sh retag.sh`

The first start downloads what the app needs.

A new version for Linux, made with GTK4, is being tried out. It needs no Node.js, looks the same, and lets you change every colour. See [gtk/README.md](gtk/README.md).

## Privacy

Everything happens on your computer. Only the map goes online: OpenStreetMap receives the areas you view, the places you search for, and the coordinates of a spot when you ask for its city name. Photos are never sent anywhere.

Presets, settings and undo copies are kept in the `data` folder next to the app.

## Development

```
npm ci
npm test            # metadata engine
npm run test:ui     # drives the real app window
npm run assets      # regenerates colours, icons and fonts
```

To include real RAW files in the tests, put some in a folder and set `RETAG_SAMPLES` to its path. [raw.pixls.us](https://raw.pixls.us) has public-domain ones.

## Built with

[ExifTool](https://exiftool.org) by Phil Harvey through [exiftool-vendored](https://github.com/photostructure/exiftool-vendored.js), [Electron](https://www.electronjs.org), [Leaflet](https://leafletjs.com), [OpenStreetMap](https://www.openstreetmap.org/copyright), and [Material Symbols](https://fonts.google.com/icons) and Roboto Flex by Google. The photos in the screenshots are public-domain samples from raw.pixls.us.

## Licence

Copyright © 2026 DrRemai

Retag is free software. You may use, change and share it under the terms of the [GNU General Public License](LICENSE), version 3 or any later version. If you pass on a changed version, its source must stay open under the same licence. It comes without any warranty.

The parts it is built with keep their own licences, including the icons (Apache 2.0) and the font (SIL Open Font License).
