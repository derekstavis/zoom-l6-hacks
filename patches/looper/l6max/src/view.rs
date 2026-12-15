//! Draw a Looper window with the stock OLED font and display compositor.
use super::*;

const BACKGROUND_LAYER: u32 = 2;
const SHAPE_LAYER: u32 = 3;
const TEXT_LAYER: u32 = 4;
const WIDGET_ID: usize = 7;
const WIDTH: u32 = GUI_DISPLAY_WIDTH;
const HEIGHT: u32 = GUI_DISPLAY_HEIGHT;
const PLAY_BITMAP: usize = 41;
const STOP_BITMAP: usize = 44;
const PENDING_CORNERS_BITMAP: usize = 88;
const PART_HEADER_Y: u32 = 24;
const PART_STATUS_Y: u16 = 48;
const PART_BOTTOM_Y: u32 = 56;
const BLACK: [u16; 1024] = [0xffff; 1024];
const WHITE: [u16; 1024] = [0xff00; 1024];

#[repr(C)]
struct StockBitmap {
    width: u16,
    height: u16,
    pixels: *const u16,
}

#[repr(C)]
struct Widget {
    layer: u8,
    reserved: u8,
    polarity: u16,
    resource: u16,
    x: u16,
    y: u16,
    width: u16,
    font: u16,
    alignment: u8,
    scroll: u8,
}

impl Widget {
    fn text(x: u16, y: u16, width: u16) -> Self {
        Self {
            layer: TEXT_LAYER as u8,
            reserved: 0,
            polarity: 0,
            resource: 0,
            x,
            y,
            width,
            font: 0,
            alignment: 0,
            scroll: 0,
        }
    }
}

struct Display {
    resource: usize,
}

impl Display {
    fn rect(&self, x: u32, y: u32, width: u32, height: u32, white: bool) {
        let (pixels, layer) = if white {
            (WHITE.as_ptr(), SHAPE_LAYER)
        } else {
            (BLACK.as_ptr(), BACKGROUND_LAYER)
        };
        self.bitmap(x, y, width, height, pixels, layer);
    }

    fn stock_bitmap(id: usize) -> &'static StockBitmap {
        // The stock table begins at the address of slot 0. Our fixed IDs point
        // to original descriptors, whose pixel storage outlives the draw.
        let table = gui_bitmap_table_entry_0.address() as *const *const StockBitmap;
        unsafe { &*read_volatile(table.add(id)) }
    }

    fn stock_icon(&self, id: usize, x: u32, y: u32) {
        let icon = Self::stock_bitmap(id);
        self.bitmap(
            x,
            y,
            u32::from(icon.width),
            u32::from(icon.height),
            icon.pixels,
            SHAPE_LAYER,
        );
    }

    fn pending_corners(&self, x: u32, column_width: u32) {
        let icon = Self::stock_bitmap(PENDING_CORNERS_BITMAP);
        // The 4 × 3 bitmap occupies one page. Each half is two pixel words.
        let left = unsafe { [*icon.pixels, *icon.pixels.add(1)] };
        let top_right = [left[1], left[0]];
        let bottom_left = left.map(flip_corner_column);
        let right_x = x + column_width - 5;
        let top = u32::from(PART_STATUS_Y) - 2;
        let bottom = u32::from(PART_STATUS_Y) + 6;
        self.bitmap(x + 3, top, 2, 3, icon.pixels, SHAPE_LAYER);
        self.bitmap(right_x, top, 2, 3, top_right.as_ptr(), SHAPE_LAYER);
        self.bitmap(x + 3, bottom, 2, 3, bottom_left.as_ptr(), SHAPE_LAYER);
        self.bitmap(
            right_x,
            bottom,
            2,
            3,
            unsafe { icon.pixels.add(2) },
            SHAPE_LAYER,
        );
    }

    fn bitmap(&self, x: u32, y: u32, width: u32, height: u32, pixels: *const u16, layer: u32) {
        let command = GuiBitmapCommand {
            opcode: 0,
            pixels,
            layer,
            x,
            y,
            right: x + width,
            bottom: y + height,
            source_right: x + width,
            reserved: 0,
        };
        unsafe { gui_display_command(&command) }
    }

    fn label(&self, mut widget: Widget, value: &[u8]) {
        let mut text = [0u16; 32];
        for (dst, src) in text.iter_mut().take(31).zip(value) {
            *dst = u16::from(*src);
        }

        // The window owns a private resource ID. Borrow the stock draw slot
        // for a synchronous draw, then restore both table entries before
        // another UI event can use the stock widget.
        widget.resource = self.resource as u16;
        unsafe {
            let widgets = gui_widget_table.address() as *mut *const Widget;
            let resources = gui_text_pointers_by_language.read() as *mut *const u16;
            let original = read_volatile(widgets.add(WIDGET_ID));
            let resource = read_volatile(resources.add(self.resource));
            write_volatile(widgets.add(WIDGET_ID), &widget);
            write_volatile(resources.add(self.resource), text.as_ptr());
            gui_draw_text_widget(WIDGET_ID as u32);
            write_volatile(resources.add(self.resource), resource);
            write_volatile(widgets.add(WIDGET_ID), original);
        }
    }

    fn looper(&self, state: &State) {
        const RECORDING: [&[u8]; PART_COUNT] = [b"REC A", b"REC B", b"REC C", b"REC D"];
        const QUEUED: [&[u8]; PART_COUNT] = [b"WAIT A", b"WAIT B", b"WAIT C", b"WAIT D"];
        const OVERDUB: [&[u8]; PART_COUNT] = [b"DUB A", b"DUB B", b"DUB C", b"DUB D"];
        let mut armed = *b"ARM A";
        armed[4] = PART_LABELS[state.target][0];
        self.label(
            Widget {
                font: 1,
                ..Widget::text(4, 0, 76)
            },
            &armed,
        );
        let transport_label = |title: &[u8]| {
            self.label(
                Widget {
                    font: 1,
                    ..Widget::text(80, 0, 48)
                },
                title,
            );
        };
        match state.transport {
            Transport::Stopped if state.take.length == 0 => transport_label(b"EMPTY"),
            Transport::Stopped => self.stock_icon(STOP_BITMAP, 97, 0),
            Transport::Playing => self.stock_icon(PLAY_BITMAP, 97, 0),
            Transport::Recording => transport_label(RECORDING[state.capture_part]),
            Transport::Queued => transport_label(QUEUED[state.capture_part]),
            Transport::Overdub => transport_label(OVERDUB[state.capture_part]),
        }
        self.rect(4, 15, 120, 1, true);
        self.rect(4, 20, 120, 1, true);
        self.rect(4, 16, 1, 4, true);
        self.rect(123, 16, 1, 4, true);
        if state.phase > 0 {
            self.rect(6, 17, u32::from(state.phase) * 5 - 1, 2, true);
        }

        let column_width = WIDTH as u16 / PART_COUNT as u16;
        for (index, part) in state.take.parts.iter().enumerate() {
            let x = index as u16 * column_width;
            let selected = state.target == index;
            if index > 0 {
                self.rect(
                    u32::from(x),
                    PART_HEADER_Y,
                    1,
                    PART_BOTTOM_Y - PART_HEADER_Y + 1,
                    true,
                );
            }
            if selected {
                self.rect(
                    u32::from(x + 2),
                    PART_HEADER_Y,
                    u32::from(column_width - 4),
                    10,
                    true,
                );
            }
            let label = |y| Widget {
                alignment: 1,
                ..Widget::text(x + 2, y, column_width - 4)
            };
            self.label(
                Widget {
                    polarity: u16::from(selected),
                    ..label(26)
                },
                PART_LABELS[index],
            );
            if state.capture_part == index {
                let marker_x = u32::from(x + 10);
                match state.transport {
                    Transport::Queued => {
                        self.rect(marker_x, PART_BOTTOM_Y, 4, 1, true);
                        self.rect(marker_x + 8, PART_BOTTOM_Y, 4, 1, true);
                    }
                    Transport::Recording | Transport::Overdub => {
                        self.rect(marker_x, PART_BOTTOM_Y, 12, 1, true);
                    }
                    Transport::Stopped | Transport::Playing => (),
                }
            }
            self.label(label(38), source(part));
            let pending = state.pending_mute & (1 << index) != 0;
            if pending {
                self.pending_corners(u32::from(x), u32::from(column_width));
                if !state.pending_label_visible {
                    continue;
                }
            }
            let status: &[u8] = match state.transport {
                _ if pending && part.muted => b"PLAY",
                _ if pending => b"MUTE",
                _ if part.passes == 0 => b"--",
                _ if part.muted => b"MUTE",
                Transport::Stopped => b"READY",
                _ => b"PLAY",
            };
            self.label(label(PART_STATUS_Y), status);
        }

        if !state.status.is_empty() {
            self.label(Widget::text(4, 57, 120), state.status);
        }
    }
}

fn flip_corner_column(column: u16) -> u16 {
    // Swap the first and third rows in both the ink and opacity bytes.
    ((column & 0x0101) << 2) | (column & 0x0202) | ((column & 0x0404) >> 2)
}

fn source(part: &Part) -> &'static [u8] {
    const SOURCES: [&[u8]; 9] = [
        b"CH1", b"CH2", b"CH3", b"CH4", b"CH5", b"CH6", b"CH7", b"CH8", b"MIDI",
    ];
    SOURCES[part.source as usize - 1]
}

pub(super) unsafe fn clear() {
    unsafe {
        for layer in [BACKGROUND_LAYER, SHAPE_LAYER, TEXT_LAYER] {
            gui_clear_layer_rect(layer, 0, 0, WIDTH, HEIGHT);
        }
    }
}

pub(super) unsafe fn draw(state: &State) {
    let resource = unsafe { menu_text_id(b"Looper text") } as usize;
    if resource == 0 {
        return;
    }
    let display = Display { resource };
    unsafe { clear() };
    display.rect(0, 0, WIDTH, HEIGHT, false);
    display.looper(state);
    unsafe { gui_publish(0) }
}
