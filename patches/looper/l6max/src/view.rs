//! Draw a Looper window with the stock OLED font and display compositor.
use super::*;

const BACKGROUND_LAYER: u32 = 2;
const SHAPE_LAYER: u32 = 3;
const TEXT_LAYER: u32 = 4;
const WIDGET_ID: usize = 7;
const WIDTH: u32 = GUI_DISPLAY_WIDTH;
const HEIGHT: u32 = GUI_DISPLAY_HEIGHT;
const CHECKERBOARD_BITMAP: usize = 23;
const PART_HEADER_Y: u32 = 14;
const PART_HEIGHT: u32 = 49;
// Reuse the same four pages for both halves of the black background.
const BLACK: [u16; WIDTH as usize * 4] = [0xffff; WIDTH as usize * 4];
// Only the black background spans the screen. White bars, headers and
// badges are at most 12 pixels tall, so two eight-pixel pages suffice.
const WHITE: [u16; WIDTH as usize * 2] = [0xff00; WIDTH as usize * 2];

const PLAY: [u16; 7] = icon([
    b"#......", b"###....", b"#####..", b"#######", b"#####..", b"###....", b"#......",
]);
const STOP: [u16; 7] = [0xff00; 7];
const RECORD: [u16; 7] = icon([
    b"..###..", b".#####.", b"#######", b"#######", b"#######", b".#####.", b"..###..",
]);

const fn icon(rows: [&[u8; 7]; 7]) -> [u16; 7] {
    // Each column stores opacity in the high byte. Zero ink draws white.
    let mut columns = [0; 7];
    let mut y = 0;
    while y < rows.len() {
        let mut x = 0;
        while x < columns.len() {
            if rows[y][x] == b'#' {
                columns[x] |= 1 << (8 + y);
            }
            x += 1;
        }
        y += 1;
    }
    columns
}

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

pub(super) unsafe fn title_resource() -> u16 {
    let widgets = gui_widget_table.address() as *const *const Widget;
    let title = unsafe { read_volatile(widgets.add(WIDGET_ID)) };
    unsafe { read_volatile(&raw const (*title).resource) }
}

pub(super) unsafe fn restore_title(resource: u16) {
    unsafe { gui_set_widget_resource(WIDGET_ID as u32, u32::from(resource)) };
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
        let pixels = match state.transport {
            Transport::Stopped => &STOP,
            Transport::Recording => &RECORD,
            Transport::Playing | Transport::Queued | Transport::Overdub => &PLAY,
        };
        self.bitmap(3, 3, 7, 7, pixels.as_ptr(), SHAPE_LAYER);
        let minutes = state.elapsed_seconds / 60;
        let seconds = state.elapsed_seconds % 60;
        let clock = [
            b'0' + (minutes / 10) as u8,
            b'0' + (minutes % 10) as u8,
            b':',
            b'0' + (seconds / 10) as u8,
            b'0' + (seconds % 10) as u8,
        ];
        self.label(Widget::text(102, 3, 25), &clock);

        const BAR_X: u32 = 14;
        const BAR_WIDTH: u32 = 83;
        let notice = match state.status {
            Status::PassInProgress => b"Pass in progress" as &[u8],
            Status::BounceUnavailable => b"Bounce unavailable",
            #[cfg(patch_feature = "sd-playback")]
            Status::LoadingClip => b"Loading loop",
            #[cfg(patch_feature = "sd-playback")]
            Status::ClipUnavailable => b"Loop unavailable",
            #[cfg(patch_feature = "sd-playback")]
            Status::CaptureUnavailable => b"Capture unavailable",
            #[cfg(patch_feature = "sd-playback")]
            Status::PreparingCapture => b"Preparing REC",
            #[cfg(patch_feature = "sd-playback")]
            Status::SavingTake => b"Saving take",
            #[cfg(patch_feature = "sd-playback")]
            Status::TakeSaved => b"Take saved",
            #[cfg(patch_feature = "sd-playback")]
            Status::SaveFailed => b"Save failed",
            #[cfg(patch_feature = "sd-playback")]
            Status::MidiFull => b"MIDI full",
            #[cfg(patch_feature = "sd-playback")]
            Status::ProjectUnavailable => b"Project unavailable",
            #[cfg(patch_feature = "sd-playback")]
            Status::OpeningProject => b"Opening project",
            #[cfg(patch_feature = "sd-playback")]
            Status::ProjectSelected => state
                .project
                .as_ref()
                .map_or(b"" as &[u8], |folder| folder.name()),
            #[cfg(patch_feature = "sd-playback")]
            Status::NewProject => b"New project",
            #[cfg(patch_feature = "sd-playback")]
            Status::NoProjects => b"No saved projects",
            _ => b"",
        };
        let (bar_y, bar_height) = if notice.is_empty() {
            (4, 6)
        } else {
            self.label(Widget::text(BAR_X as u16, 0, BAR_WIDTH as u16), notice);
            (9, 4)
        };
        self.rect(BAR_X, bar_y, BAR_WIDTH, 1, true);
        self.rect(BAR_X, bar_y + bar_height - 1, BAR_WIDTH, 1, true);
        self.rect(BAR_X, bar_y + 1, 1, bar_height - 2, true);
        self.rect(BAR_X + BAR_WIDTH - 1, bar_y + 1, 1, bar_height - 2, true);
        if state.phase > 0 {
            self.rect(
                BAR_X + 2,
                bar_y + bar_height / 2 - 1,
                u32::from(state.phase) * (BAR_WIDTH - 3) / 24,
                2,
                true,
            );
        }

        // Take one source column from each eight-pixel page of the stock fill.
        let checker = Self::stock_bitmap(CHECKERBOARD_BITMAP);
        let mut divider = [0; PART_HEIGHT.div_ceil(8) as usize];
        for (page, pixels) in divider.iter_mut().enumerate() {
            *pixels = unsafe { *checker.pixels.add(page * usize::from(checker.width)) };
        }
        let column_width = WIDTH as u16 / PART_COUNT as u16;
        for (index, part) in state.take.parts.iter().enumerate() {
            let x = index as u16 * column_width;
            let selected = state.target == index;
            if index > 0 {
                self.bitmap(
                    u32::from(x),
                    PART_HEADER_Y,
                    1,
                    PART_HEIGHT,
                    divider.as_ptr(),
                    SHAPE_LAYER,
                );
            }
            if selected {
                self.rect(
                    u32::from(x + 2),
                    PART_HEADER_Y,
                    u32::from(column_width - 3),
                    12,
                    true,
                );
            }
            self.label(
                Widget {
                    font: 1,
                    polarity: u16::from(selected),
                    ..Widget::text(x + 3, PART_HEADER_Y as u16, 9)
                },
                PART_LABELS[index],
            );
            self.label(
                Widget {
                    polarity: u16::from(selected),
                    alignment: 1,
                    ..Widget::text(x + 12, 17, 18)
                },
                source(part),
            );

            let label = |y| Widget {
                alignment: 1,
                ..Widget::text(x + 2, y, column_width - 4)
            };
            let action_label = |y| Widget {
                alignment: 1,
                ..Widget::text(x + 3, y, column_width - 4)
            };
            let capture = if state.capture_part == index {
                match state.transport {
                    Transport::Queued => b"QUEUED" as &[u8],
                    Transport::Recording => b"RECORD",
                    Transport::Overdub => b"OVERDUB",
                    _ => b"",
                }
            } else {
                b""
            };
            let recording = !capture.is_empty() && state.transport != Transport::Queued;
            let playback: &[u8] = match state.transport {
                _ if part.passes == 0 && recording => b"",
                _ if part.passes == 0 => b"EMPTY",
                _ if part.muted => b"MUTE",
                Transport::Stopped => b"READY",
                _ => b"PLAY",
            };
            self.label(label(30), playback);

            let badge = match (capture.is_empty() && state.undo_part == index, state.status) {
                (true, Status::Undo) => b"UNDO",
                (true, Status::Redo) => b"REDO",
                _ => capture,
            };
            if !badge.is_empty() {
                let left = u32::from(x + 2);
                let width = u32::from(column_width - 3);
                if recording {
                    self.rect(left, 41, width, 11, true);
                } else {
                    self.rect(left, 41, width, 1, true);
                    self.rect(left, 51, width, 1, true);
                    self.rect(left, 42, 1, 9, true);
                    self.rect(left + width - 1, 42, 1, 9, true);
                }
                self.label(
                    Widget {
                        polarity: u16::from(recording),
                        ..action_label(43)
                    },
                    badge,
                );
            }
            if state.pending_mute & (1 << index) != 0 {
                self.label(
                    action_label(55),
                    if part.muted { b"TO PLAY" } else { b"TO MUTE" },
                );
            }
        }
    }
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
    display.rect(0, 0, WIDTH, HEIGHT / 2, false);
    display.rect(0, HEIGHT / 2, WIDTH, HEIGHT / 2, false);
    display.looper(state);
    unsafe { gui_publish(0) }
}
