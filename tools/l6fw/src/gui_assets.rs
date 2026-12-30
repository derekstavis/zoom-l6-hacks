//! The GUI's fonts and bitmaps, extracted from a MAIN image for tools that
//! draw the display themselves. Nothing here is stored in the repository: the
//! assets come from the user's own firmware every time.

use crate::startup::Initialized;
use core::mem::offset_of;
use firmware_api::l6max;
use serde::{Deserialize, Serialize};

/// One glyph: its codepoint, its advance and height in pixels, and its ink
/// as `ceil(height / 8)` pages of `width` column bytes, bit 0 at the top.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Glyph {
    pub codepoint: u16,
    pub width: u8,
    pub height: u8,
    pub pages: Vec<u8>,
}

/// A font's glyphs, sorted by codepoint.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Font {
    pub glyphs: Vec<Glyph>,
}

impl Font {
    pub fn glyph(&self, codepoint: u16) -> Option<&Glyph> {
        self.glyphs
            .binary_search_by_key(&codepoint, |glyph| glyph.codepoint)
            .ok()
            .map(|index| &self.glyphs[index])
    }
}

/// A bitmap: `ceil(height / 8)` pages of `width` column words, ink in the
/// low byte and opacity in the high byte, bit 0 at the top.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bitmap {
    pub width: u16,
    pub height: u16,
    pub words: Vec<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuiAssets {
    pub fonts: Vec<Font>,
    /// By bitmap ID; ID 0 has none.
    pub bitmaps: Vec<Option<Bitmap>>,
}

/// Extract the GUI assets of an L6max MAIN image.
pub fn l6max(image: &[u8]) -> Result<GuiAssets, String> {
    let memory = Initialized::new(crate::Model::L6max, image)?;
    let mut fonts = Vec::with_capacity(l6max::GUI_FONT_COUNT);
    for font in 0..l6max::GUI_FONT_COUNT as u32 {
        let records = memory.u32(l6max::gui_font_glyphs + font * 4)?;
        let count = memory.u32(l6max::gui_font_glyph_counts + font * 4)?;
        let mut glyphs = Vec::with_capacity(count as usize);
        for index in 0..count {
            let record = memory.u32(records + index * 4)?;
            let field = |name: usize| record + name as u32;
            let codepoint = memory.u16(field(offset_of!(l6max::Glyph, codepoint)))?;
            let width = memory.bytes(field(offset_of!(l6max::Glyph, width)), 1)?[0];
            let height = memory.bytes(field(offset_of!(l6max::Glyph, height)), 1)?[0];
            let pixels = memory.u32(field(offset_of!(l6max::Glyph, pixels)))?;
            let len = usize::from(height).div_ceil(8) * usize::from(width);
            glyphs.push(Glyph {
                codepoint,
                width,
                height,
                pages: memory.bytes(pixels, len)?.to_vec(),
            });
        }
        if !glyphs.is_sorted_by_key(|glyph| glyph.codepoint) {
            return Err(format!("font {font}'s glyphs are not sorted by codepoint"));
        }
        fonts.push(Font { glyphs });
    }
    let mut bitmaps = vec![None];
    for id in 1..=l6max::GUI_BITMAP_COUNT as u32 {
        let descriptor = memory.u32(l6max::gui_bitmap_table + id * 4)?;
        let field = |name: usize| descriptor + name as u32;
        let width = memory.u16(field(offset_of!(l6max::Bitmap, width)))?;
        let height = memory.u16(field(offset_of!(l6max::Bitmap, height)))?;
        let pixels = memory.u32(field(offset_of!(l6max::Bitmap, pixels)))?;
        let count = usize::from(height).div_ceil(8) * usize::from(width);
        let words = memory
            .bytes(pixels, count * 2)?
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .collect();
        bitmaps.push(Some(Bitmap {
            width,
            height,
            words,
        }));
    }
    Ok(GuiAssets { fonts, bitmaps })
}
