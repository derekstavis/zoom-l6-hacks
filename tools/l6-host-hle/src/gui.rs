//! The GUI as a scene: what each compositor layer was asked to draw, from the
//! widget and background descriptors and text resources in guest memory.
//!
//! The drawing calls follow the documented contracts in `firmware-api`: a
//! widget draws its text resource with its font, position and polarity; a
//! background places its bitmap; a clear empties a rectangle of a layer; a
//! publish makes the frame what the display shows. The scene records those
//! requests without pixels; rasterizing it uses the fonts and bitmaps `l6fw`
//! extracts from the image.

use crate::Error;
use crate::memory::Guest;
use core::mem::{offset_of, size_of};
use firmware_api::l6max::{self, BackgroundId, BitmapId, TextId, WidgetId};
use l6fw::gui_assets::{Bitmap, Font, Glyph, GuiAssets};
use serde::{Deserialize, Serialize};

/// Compositor layers with pixel planes.
pub const LAYERS: usize = 9;

pub const WIDTH: u16 = l6max::GUI_DISPLAY_WIDTH as u16;
pub const HEIGHT: u16 = l6max::GUI_DISPLAY_HEIGHT as u16;
/// Resources longer than this are not drawn.
const MAX_TEXT: u32 = 256;

/// One request to a layer, in the order it was made.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Element {
    Text {
        widget: u16,
        text: String,
        x: u16,
        y: u16,
        width: u16,
        font: u16,
        /// 0 white ink, nonzero black.
        polarity: u16,
        align: u8,
    },
    Bitmap {
        background: u16,
        bitmap: u16,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
    },
    /// Empties `x0..x1`, `y0..y1`.
    Clear { x0: u16, y0: u16, x1: u16, y1: u16 },
    /// A bitmap a payload supplied, laid out as stock bitmaps are: a word
    /// per column of each eight-row page.
    Pixels {
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        words: Vec<u16>,
    },
    /// Empties a text widget's box: its width, and the height of its font's
    /// tallest glyph.
    ClearText {
        x: u16,
        y: u16,
        width: u16,
        font: u16,
    },
}

/// What each layer holds since it was last cleared whole.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Scene {
    pub layers: [Vec<Element>; LAYERS],
}

impl Scene {
    fn layer(&mut self, layer: u16) -> Result<&mut Vec<Element>, Error> {
        self.layers
            .get_mut(usize::from(layer))
            .ok_or_else(|| Error::Unsupported {
                service: format!("drawing on compositor layer {layer}"),
                payload: "the GUI, which has planes for layers 0 to 8".into(),
            })
    }
}

/// The frame being drawn and the last one published, and with firmware the
/// fonts and bitmaps to rasterize it.
#[derive(Clone, Debug, Default)]
pub struct Gui {
    drawing: Scene,
    published: Scene,
    /// How many frames have been published.
    generation: u64,
    assets: Option<std::sync::Arc<GuiAssets>>,
}

impl Gui {
    /// The frame the display shows.
    pub fn published(&self) -> &Scene {
        &self.published
    }

    /// How many frames have been published.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    pub fn rasterizes(&self) -> bool {
        self.assets.is_some()
    }

    pub fn set_assets(&mut self, assets: GuiAssets) {
        self.assets = Some(std::sync::Arc::new(assets));
    }

    /// Make the frame being drawn the one the display shows. With assets, it
    /// is rasterized into `gui_display_framebuffer`, as the display task
    /// publishes it.
    pub fn publish(&mut self, guest: &mut Guest) -> Result<(), Error> {
        self.published = self.drawing.clone();
        self.generation += 1;
        if let Some(assets) = &self.assets {
            let frame = render(&self.published, assets)?;
            guest.write(l6max::gui_display_framebuffer, &frame)?;
        }
        Ok(())
    }

    /// Clear `x0..x1`, `y0..y1` of `layer`. Clearing the whole screen empties
    /// the layer.
    pub fn clear(&mut self, layer: u16, x0: u16, y0: u16, x1: u16, y1: u16) -> Result<(), Error> {
        let elements = self.drawing.layer(layer)?;
        if x0 == 0 && y0 == 0 && x1 >= WIDTH && y1 >= HEIGHT {
            elements.clear();
        } else {
            elements.push(Element::Clear { x0, y0, x1, y1 });
        }
        Ok(())
    }

    pub fn clear_all(&mut self, layers: u16) -> Result<(), Error> {
        (0..layers).try_for_each(|layer| self.clear(layer, 0, 0, WIDTH, HEIGHT))
    }

    /// `gui_clear_text_widget`: empty a widget's box on its layer.
    pub fn clear_widget(&mut self, guest: &Guest, widget: WidgetId) -> Result<(), Error> {
        let record = Widget::read(guest, widget)?;
        self.drawing.layer(record.layer)?.push(Element::ClearText {
            x: record.x,
            y: record.y,
            width: record.width,
            font: record.font,
        });
        Ok(())
    }

    /// `gui_draw_text_widget`: draw a widget's text resource. Resource 0
    /// draws nothing.
    pub fn draw_widget(&mut self, guest: &Guest, widget: WidgetId) -> Result<(), Error> {
        let record = Widget::read(guest, widget)?;
        let text = match record.resource {
            TextId(0) => String::new(),
            resource => text(guest, resource)?,
        };
        if text.encode_utf16().count() as u32 > MAX_TEXT {
            return Ok(());
        }
        self.drawing.layer(record.layer)?.push(Element::Text {
            widget: widget.0 as u16,
            text,
            x: record.x,
            y: record.y,
            width: record.width,
            font: record.font,
            polarity: record.polarity,
            align: record.align,
        });
        Ok(())
    }

    /// `gui_draw_background`: place a background's bitmap. Bitmap 0 draws
    /// nothing.
    pub fn draw_background(
        &mut self,
        guest: &Guest,
        background: BackgroundId,
    ) -> Result<(), Error> {
        let record = Background::read(guest, background)?;
        if record.bitmap == 0 {
            return Ok(());
        }
        self.drawing.layer(record.layer)?.push(Element::Bitmap {
            background: background.0 as u16,
            bitmap: record.bitmap,
            x: record.x,
            y: record.y,
            width: record.width,
            height: record.height,
        });
        Ok(())
    }

    /// `gui_display_command`'s bitmap command: draw `width` × `height`
    /// pixels from `pixels`, whose rows are `stride` words apart per page.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_pixels(
        &mut self,
        guest: &Guest,
        layer: u16,
        x: u16,
        y: u16,
        width: u16,
        height: u16,
        stride: u16,
        pixels: u32,
    ) -> Result<(), Error> {
        let mut words = Vec::with_capacity(usize::from(width) * usize::from(height.div_ceil(8)));
        for page in 0..u32::from(height.div_ceil(8)) {
            for column in 0..u32::from(width) {
                words.push(guest.u16(pixels + 2 * (page * u32::from(stride) + column))?);
            }
        }
        self.drawing.layer(layer)?.push(Element::Pixels {
            x,
            y,
            width,
            height,
            words,
        });
        Ok(())
    }

    /// `gui_clear_background`: clear the rectangle a background covers.
    pub fn clear_background(
        &mut self,
        guest: &Guest,
        background: BackgroundId,
    ) -> Result<(), Error> {
        let record = Background::read(guest, background)?;
        self.clear(
            record.layer,
            record.x,
            record.y,
            record.x + record.width,
            record.y + record.height,
        )
    }
}

/// A widget descriptor, `l6max::Widget`, as the HLE uses it.
#[derive(Clone, Copy, Debug)]
pub struct Widget {
    pub layer: u16,
    pub polarity: u16,
    pub resource: TextId,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub font: u16,
    pub align: u8,
}

impl Widget {
    pub const POLARITY: u32 = offset_of!(l6max::Widget, polarity) as u32;
    pub const RESOURCE: u32 = offset_of!(l6max::Widget, resource) as u32;
    pub const X: u32 = offset_of!(l6max::Widget, x) as u32;
    pub const Y: u32 = offset_of!(l6max::Widget, y) as u32;
    pub const WIDTH: u32 = offset_of!(l6max::Widget, width) as u32;

    pub fn address(guest: &Guest, widget: WidgetId) -> Result<u32, Error> {
        if widget.index() >= l6max::GUI_WIDGET_COUNT {
            return Err(unsupported(format!("text widget {}", widget.0)));
        }
        match guest.u32(l6max::gui_widget_table + widget.0 * 4)? {
            0 => Err(unsupported(format!("text widget {}", widget.0))),
            address => Ok(address),
        }
    }

    pub fn read(guest: &Guest, widget: WidgetId) -> Result<Self, Error> {
        let address = Self::address(guest, widget)?;
        let bytes = guest.bytes(address, size_of::<l6max::Widget>())?;
        let half = |offset: usize| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        Ok(Self {
            layer: u16::from(bytes[offset_of!(l6max::Widget, layer)]),
            polarity: half(offset_of!(l6max::Widget, polarity)),
            resource: TextId(u32::from(half(offset_of!(l6max::Widget, resource)))),
            x: half(offset_of!(l6max::Widget, x)),
            y: half(offset_of!(l6max::Widget, y)),
            width: half(offset_of!(l6max::Widget, width)),
            font: half(offset_of!(l6max::Widget, font)),
            align: bytes[offset_of!(l6max::Widget, alignment)],
        })
    }
}

/// A background descriptor, `l6max::Background`, as the HLE uses it.
#[derive(Clone, Copy, Debug)]
pub struct Background {
    pub layer: u16,
    pub bitmap: u16,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

impl Background {
    pub const BITMAP: u32 = offset_of!(l6max::Background, bitmap) as u32;
    pub const WIDTH: u32 = offset_of!(l6max::Background, width) as u32;

    pub fn address(guest: &Guest, background: BackgroundId) -> Result<u32, Error> {
        if background.index() >= l6max::GUI_BACKGROUND_COUNT {
            return Err(unsupported(format!("background {}", background.0)));
        }
        match guest.u32(l6max::gui_background_table + background.0 * 4)? {
            0 => Err(unsupported(format!("background {}", background.0))),
            address => Ok(address),
        }
    }

    pub fn read(guest: &Guest, background: BackgroundId) -> Result<Self, Error> {
        let address = Self::address(guest, background)?;
        let bytes = guest.bytes(address, size_of::<l6max::Background>())?;
        let half = |offset: usize| u16::from_le_bytes([bytes[offset], bytes[offset + 1]]);
        Ok(Self {
            layer: half(offset_of!(l6max::Background, layer)),
            bitmap: half(offset_of!(l6max::Background, bitmap)),
            x: half(offset_of!(l6max::Background, x)),
            y: half(offset_of!(l6max::Background, y)),
            width: half(offset_of!(l6max::Background, width)),
            height: half(offset_of!(l6max::Background, height)),
        })
    }
}

fn unsupported(what: String) -> Error {
    Error::Unsupported {
        service: what,
        payload: "the GUI, which found no descriptor for it in the image".into(),
    }
}

/// The buffer and capacity of language 0 text resource `id`.
fn resource(guest: &Guest, id: TextId) -> Result<(u32, u16), Error> {
    let pointers = guest.u32(l6max::gui_text_pointers_by_language)?;
    let lengths = guest.u32(l6max::gui_text_lengths_by_language)?;
    let buffer = guest.u32(pointers + id.0 * 4)?;
    let capacity = guest.u16(lengths + id.0 * 2)?;
    Ok((buffer, capacity))
}

/// Language 0 text resource `id`, up to its terminator or capacity.
pub fn text(guest: &Guest, id: TextId) -> Result<String, Error> {
    let (buffer, capacity) = resource(guest, id)?;
    if buffer == 0 {
        return Ok(String::new());
    }
    let mut units = Vec::new();
    for index in 0..(u32::from(capacity) + 1).min(MAX_TEXT + 1) {
        match guest.u16(buffer + index * 2)? {
            0 => break,
            unit => units.push(unit),
        }
    }
    Ok(String::from_utf16_lossy(&units))
}

/// `gui_set_widget_text`: copy `units` into the widget's resource buffer,
/// at most `min(len + 1, capacity)` units. When the text fills the capacity,
/// the terminator after the buffer ends it.
pub fn set_widget_text(guest: &mut Guest, widget: WidgetId, units: &[u16]) -> Result<(), Error> {
    let record = Widget::read(guest, widget)?;
    let (buffer, capacity) = resource(guest, record.resource)?;
    if buffer == 0 {
        return Ok(());
    }
    let count = (units.len() + 1).min(usize::from(capacity));
    let mut bytes = Vec::with_capacity(count * 2);
    for index in 0..count {
        bytes.extend(units.get(index).copied().unwrap_or(0).to_le_bytes());
    }
    guest.write(buffer, &bytes)
}

/// Write the half-word field at `offset` of widget `widget`'s descriptor.
pub fn set_widget_field(
    guest: &mut Guest,
    widget: WidgetId,
    offset: u32,
    value: u16,
) -> Result<(), Error> {
    let address = Widget::address(guest, widget)?;
    guest.write(address + offset, &value.to_le_bytes())
}

/// Point widget `widget` at text resource `text`.
pub fn set_widget_resource(guest: &mut Guest, widget: WidgetId, text: TextId) -> Result<(), Error> {
    set_widget_field(guest, widget, Widget::RESOURCE, text.0 as u16)
}

/// Point background `background` at bitmap `bitmap`.
pub fn set_background_bitmap(
    guest: &mut Guest,
    background: BackgroundId,
    bitmap: BitmapId,
) -> Result<(), Error> {
    set_background_field(guest, background, Background::BITMAP, bitmap.0 as u16)
}

/// Write the half-word field at `offset` of background `background`'s descriptor.
pub fn set_background_field(
    guest: &mut Guest,
    background: BackgroundId,
    offset: u32,
    value: u16,
) -> Result<(), Error> {
    let address = Background::address(guest, background)?;
    guest.write(address + offset, &value.to_le_bytes())
}

/// One layer's pixels: whether each is opaque, and if so whether its ink is
/// black.
#[derive(Clone)]
struct Plane {
    opaque: Vec<bool>,
    black: Vec<bool>,
}

impl Plane {
    fn new() -> Self {
        let pixels = usize::from(WIDTH) * usize::from(HEIGHT);
        Self {
            opaque: vec![false; pixels],
            black: vec![false; pixels],
        }
    }

    fn set(&mut self, x: i32, y: i32, black: bool) {
        if (0..i32::from(WIDTH)).contains(&x) && (0..i32::from(HEIGHT)).contains(&y) {
            let index = y as usize * usize::from(WIDTH) + x as usize;
            self.opaque[index] = true;
            self.black[index] = black;
        }
    }

    fn clear(&mut self, x0: u16, y0: u16, x1: u16, y1: u16) {
        for y in y0..y1.min(HEIGHT) {
            for x in x0..x1.min(WIDTH) {
                let index = usize::from(y) * usize::from(WIDTH) + usize::from(x);
                self.opaque[index] = false;
                self.black[index] = false;
            }
        }
    }
}

/// The glyphs a widget's text draws with: each character's glyph, or the
/// font's `?` for a control character or one the font lacks.
fn glyphs<'a>(font: &'a Font, text: &str) -> Result<Vec<&'a Glyph>, Error> {
    let fallback = font.glyph(u16::from(b'?'));
    text.encode_utf16()
        .map(|unit| {
            (unit >= 0x20)
                .then(|| font.glyph(unit))
                .flatten()
                .or(fallback)
                .ok_or_else(|| Error::Unsupported {
                    service: format!("drawing {unit:#06x} in a font without it or `?`"),
                    payload: "the GUI".into(),
                })
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_text(
    plane: &mut Plane,
    assets: &GuiAssets,
    text: &str,
    x: u16,
    y: u16,
    width: u16,
    font: u16,
    polarity: u16,
    align: u8,
) -> Result<(), Error> {
    let font = assets
        .fonts
        .get(usize::from(font))
        .ok_or_else(|| Error::Unsupported {
            service: format!("font {font}"),
            payload: "the GUI".into(),
        })?;
    let glyphs = glyphs(font, text)?;
    let total: i32 = glyphs.iter().map(|glyph| i32::from(glyph.width)).sum();
    let (left, width) = (i32::from(x), i32::from(width));
    let start = match align {
        _ if total > width && align == 2 => left + width - total,
        _ if total > width => left,
        1 => left + (width - total) / 2,
        2 => left + width - total,
        _ => left,
    };
    let mut column = start;
    for glyph in glyphs {
        for gx in 0..i32::from(glyph.width) {
            let px = column + gx;
            if px < left || px >= left + width {
                continue;
            }
            for gy in 0..i32::from(glyph.height) {
                let byte = glyph.pages[(gy / 8) as usize * usize::from(glyph.width) + gx as usize];
                if byte & (1 << (gy % 8)) != 0 {
                    plane.set(px, i32::from(y) + gy, polarity != 0);
                }
            }
        }
        column += i32::from(glyph.width);
    }
    Ok(())
}

fn draw_bitmap(plane: &mut Plane, bitmap: &Bitmap, x: u16, y: u16, width: u16, height: u16) {
    for bx in 0..bitmap.width.min(width) {
        for by in 0..bitmap.height.min(height) {
            let word =
                bitmap.words[usize::from(by / 8) * usize::from(bitmap.width) + usize::from(bx)];
            let bit = 1 << (by % 8);
            if (word >> 8) & bit != 0 {
                plane.set(i32::from(x + bx), i32::from(y + by), word & bit != 0);
            }
        }
    }
}

/// Composite `scene` into the display framebuffer: SSD1306 pages, a set bit
/// a lit (white) pixel, rows bottom up as the panel is mounted.
pub fn render(scene: &Scene, assets: &GuiAssets) -> Result<[u8; 1024], Error> {
    let mut planes = vec![Plane::new(); LAYERS];
    for (plane, elements) in planes.iter_mut().zip(&scene.layers) {
        for element in elements {
            match element {
                Element::Text {
                    text,
                    x,
                    y,
                    width,
                    font,
                    polarity,
                    align,
                    ..
                } => draw_text(
                    plane, assets, text, *x, *y, *width, *font, *polarity, *align,
                )?,
                Element::Bitmap {
                    bitmap,
                    x,
                    y,
                    width,
                    height,
                    ..
                } => {
                    let pixels = assets
                        .bitmaps
                        .get(usize::from(*bitmap))
                        .and_then(Option::as_ref)
                        .ok_or_else(|| Error::Unsupported {
                            service: format!("bitmap {bitmap}"),
                            payload: "the GUI".into(),
                        })?;
                    draw_bitmap(plane, pixels, *x, *y, *width, *height);
                }
                Element::Clear { x0, y0, x1, y1 } => plane.clear(*x0, *y0, *x1, *y1),
                Element::Pixels {
                    x,
                    y,
                    width,
                    height,
                    words,
                } => {
                    let bitmap = Bitmap {
                        width: *width,
                        height: *height,
                        words: words.clone(),
                    };
                    draw_bitmap(plane, &bitmap, *x, *y, *width, *height);
                }
                Element::ClearText { x, y, width, font } => {
                    let height = assets
                        .fonts
                        .get(usize::from(*font))
                        .and_then(|font| font.glyphs.iter().map(|glyph| glyph.height).max())
                        .unwrap_or(0);
                    plane.clear(
                        *x,
                        *y,
                        x.saturating_add(*width),
                        y.saturating_add(u16::from(height)),
                    );
                }
            }
        }
    }
    let mut frame = [0u8; 1024];
    for y in 0..usize::from(HEIGHT) {
        for x in 0..usize::from(WIDTH) {
            let index = y * usize::from(WIDTH) + x;
            let lit = planes
                .iter()
                .rev()
                .find(|plane| plane.opaque[index])
                .is_some_and(|plane| !plane.black[index]);
            if lit {
                let row = usize::from(HEIGHT) - 1 - y;
                frame[row / 8 * usize::from(WIDTH) + x] |= 1 << (row % 8);
            }
        }
    }
    Ok(frame)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font whose glyphs are solid `width`×2 blocks.
    fn block_font(glyphs: &[(u8, u8)]) -> Font {
        Font {
            glyphs: glyphs
                .iter()
                .map(|&(codepoint, width)| Glyph {
                    codepoint: u16::from(codepoint),
                    width,
                    height: 2,
                    pages: vec![0b11; usize::from(width)],
                })
                .collect(),
        }
    }

    fn lit(frame: &[u8; 1024], x: usize, y: usize) -> bool {
        let row = 63 - y;
        frame[row / 8 * 128 + x] & (1 << (row % 8)) != 0
    }

    fn text(layer: usize, x: u16, width: u16, align: u8, polarity: u16, text: &str) -> Scene {
        let mut scene = Scene::default();
        scene.layers[layer].push(Element::Text {
            widget: 0,
            text: text.into(),
            x,
            y: 0,
            width,
            font: 0,
            polarity,
            align,
        });
        scene
    }

    fn row(frame: &[u8; 1024]) -> String {
        (0..16)
            .map(|x| if lit(frame, x, 0) { '#' } else { '.' })
            .collect()
    }

    #[test]
    fn text_aligns_clips_and_falls_back_to_question_mark() {
        let assets = GuiAssets {
            fonts: vec![block_font(&[(b'?', 1), (b'A', 2), (b'B', 3)])],
            bitmaps: vec![None],
        };
        let render = |scene: &Scene| render(scene, &assets).unwrap();
        assert_eq!(
            row(&render(&text(0, 1, 10, 0, 0, "AB"))),
            ".#####.........."
        );
        assert_eq!(
            row(&render(&text(0, 1, 10, 1, 0, "AB"))),
            "...#####........"
        );
        assert_eq!(
            row(&render(&text(0, 1, 10, 2, 0, "AB"))),
            "......#####....."
        );
        // Too wide: left-aligned text loses its tail, right-aligned its head.
        assert_eq!(row(&render(&text(0, 1, 3, 0, 0, "AB"))), ".###............");
        assert_eq!(row(&render(&text(0, 1, 3, 2, 0, "AB"))), ".###............");
        // A character the font lacks draws as `?`.
        assert_eq!(
            row(&render(&text(0, 0, 10, 0, 0, "A\u{1}Z"))),
            "####............"
        );
    }

    #[test]
    fn upper_opaque_layers_cover_lower_ones_and_clears_uncover() {
        let mut band = Bitmap {
            width: 4,
            height: 1,
            words: vec![0x0100; 4],
        };
        let assets = GuiAssets {
            fonts: vec![block_font(&[(b'A', 2)])],
            bitmaps: vec![None, Some(band.clone())],
        };
        // A white band on layer 0, black text over it on layer 1.
        let mut scene = text(1, 1, 10, 0, 1, "A");
        scene.layers[0].push(Element::Bitmap {
            background: 0,
            bitmap: 1,
            x: 0,
            y: 0,
            width: 4,
            height: 1,
        });
        let frame = render(&scene, &assets).unwrap();
        assert_eq!(row(&frame), "#..#............");
        scene.layers[1].push(Element::Clear {
            x0: 0,
            y0: 0,
            x1: 2,
            y1: 1,
        });
        assert_eq!(row(&render(&scene, &assets).unwrap()), "##.#............");
        // Transparent bitmap pixels leave the layer below visible.
        band.words[1] = 0;
        let assets = GuiAssets {
            bitmaps: vec![None, Some(band)],
            ..assets
        };
        scene.layers[1].clear();
        assert_eq!(row(&render(&scene, &assets).unwrap()), "#.##............");
    }
}
