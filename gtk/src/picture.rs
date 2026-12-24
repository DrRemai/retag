//! Turns photos into something the window can draw.
use crate::engine::Engine;
use gtk::gdk_pixbuf::{Pixbuf, PixbufLoader, PixbufRotation};
use gtk::prelude::*;
use gtk::{gdk, glib};
use std::path::Path;

/// Pixels that may travel between threads, which GTK's own pictures may not
pub struct Pixels {
    pub width: i32,
    pub height: i32,
    stride: usize,
    alpha: bool,
    bytes: glib::Bytes,
}
impl Pixels {
    pub fn texture(&self) -> gdk::Texture {
        let format = if self.alpha { gdk::MemoryFormat::R8g8b8a8 } else { gdk::MemoryFormat::R8g8b8 };
        gdk::MemoryTexture::new(self.width, self.height, format, &self.bytes, self.stride).upcast()
    }
    pub fn size(&self) -> usize {
        self.bytes.len()
    }
}

/// Shrinks to fit the box and turns the right way up
fn finish(p: &Pixbuf, turn: Option<u8>, max: i32) -> Option<Pixels> {
    let longest = p.width().max(p.height());
    let p = if longest > max {
        let part = |n: i32| (n as i64 * max as i64 / longest as i64).max(1) as i32;
        p.scale_simple(part(p.width()), part(p.height()), gtk::gdk_pixbuf::InterpType::Bilinear)?
    } else {
        p.clone()
    };
    use PixbufRotation::{Clockwise, Counterclockwise, Upsidedown};
    let p = match turn {
        Some(2) => p.flip(true)?,
        Some(3) => p.rotate_simple(Upsidedown)?,
        Some(4) => p.flip(false)?,
        Some(5) => p.rotate_simple(Clockwise)?.flip(true)?,
        Some(6) => p.rotate_simple(Clockwise)?,
        Some(7) => p.rotate_simple(Counterclockwise)?.flip(true)?,
        Some(8) => p.rotate_simple(Counterclockwise)?,
        _ => p,
    };
    Some(Pixels { width: p.width(), height: p.height(), stride: p.rowstride() as usize, alpha: p.has_alpha(), bytes: p.read_pixel_bytes() })
}

/// The orientation a JPEG states about itself (1 to 8)
pub fn turn_of(jpeg: &[u8]) -> Option<u8> {
    let be = |at: usize| Some(u16::from_be_bytes(jpeg.get(at..at + 2)?.try_into().ok()?));
    let mut i = 2;
    while *jpeg.get(i)? == 0xff && *jpeg.get(i + 1)? != 0xda {
        let size = be(i + 2)? as usize;
        if jpeg[i + 1] == 0xe1 && jpeg.get(i + 4..i + 10)? == b"Exif\0\0" {
            let t = jpeg.get(i + 10..i + 2 + size)?;
            let little = *t.first()? == b'I';
            let u16_at = |at: usize| Some({ let b: [u8; 2] = t.get(at..at + 2)?.try_into().ok()?; if little { u16::from_le_bytes(b) } else { u16::from_be_bytes(b) } });
            let u32_at = |at: usize| Some({ let b: [u8; 4] = t.get(at..at + 4)?.try_into().ok()?; if little { u32::from_le_bytes(b) } else { u32::from_be_bytes(b) } });
            let dir = u32_at(4)? as usize;
            let entry = (0..u16_at(dir)? as usize).map(|n| dir + 2 + n * 12).find(|at| u16_at(*at) == Some(0x0112))?;
            return u16_at(entry + 8).and_then(|v| u8::try_from(v).ok()).filter(|v| (1..=8).contains(v));
        }
        i += 2 + size;
    }
    None
}

fn from_bytes(bytes: &[u8]) -> Option<Pixbuf> {
    let loader = PixbufLoader::new();
    let written = loader.write(bytes);
    let closed = loader.close();
    written.and(closed).ok()?;
    loader.pixbuf()
}

/// The photo, no larger than asked for. `turn` is what a RAW says about its previews, which often do not say it themselves.
pub fn load(engine: &Engine, file: &Path, raw: bool, turn: u8, max: i32, large: bool) -> Option<Pixels> {
    if !raw && let Ok(p) = Pixbuf::from_file(file) {
        let turn = p.option("orientation").and_then(|o| o.parse().ok());
        return finish(&p, turn, max);
    }
    let mut tags = ["PreviewImage", "JpgFromRaw", "OtherImage", "ThumbnailImage", "PhotoshopThumbnail"];
    if large {
        tags.swap(0, 1);
    }
    tags.iter().find_map(|tag| {
        let jpeg = engine.raw_tool.picture(tag, file)?;
        finish(&from_bytes(&jpeg)?, turn_of(&jpeg).or(raw.then_some(turn)), max)
    })
}
