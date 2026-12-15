//! Draw a Looper window with the stock OLED font and display compositor.
use super::*;

const BACKGROUND_LAYER: u32 = 2;
const SHAPE_LAYER: u32 = 3;
const TEXT_LAYER: u32 = 4;
const WIDGET_ID: usize = 7;
const WIDTH: u32 = GUI_DISPLAY_WIDTH;
const HEIGHT: u32 = GUI_DISPLAY_HEIGHT;
const BLACK: [u16; 1024] = [0xffff; 1024];
const WHITE: [u16; 1024] = [0xff00; 1024];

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

struct Display {
    resource: usize,
}

impl Display {
    fn rect(&self, x: u32, y: u32, width: u32, height: u32, white: bool) {
        let command = GuiBitmapCommand {
            opcode: 0,
            pixels: if white {
                WHITE.as_ptr()
            } else {
                BLACK.as_ptr()
            },
            layer: if white { SHAPE_LAYER } else { BACKGROUND_LAYER },
            x,
            y,
            right: x + width,
            bottom: y + height,
            source_right: x + width,
            reserved: 0,
        };
        unsafe { gui_display_command(&command) }
    }

    fn label(&self, x: u16, y: u16, value: &[u8], inverted: bool) {
        let mut text = [0u16; 32];
        for (dst, src) in text.iter_mut().take(31).zip(value) {
            *dst = u16::from(*src);
        }

        // The window owns a private resource ID. Borrow the stock draw slot
        // for a synchronous draw, then restore both table entries before
        // another UI event can use the stock widget.
        let widget = Widget {
            layer: TEXT_LAYER as u8,
            reserved: 0,
            polarity: u16::from(inverted),
            resource: self.resource as u16,
            x,
            y,
            width: WIDTH as u16 - x,
            font: if y == 52 { 0 } else { 1 },
            alignment: 0,
            scroll: 0,
        };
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
        let word: &[u8] = match state.transport {
            Transport::Stopped if state.take.length == 0 => b"EMPTY",
            Transport::Stopped => b"STOP",
            Transport::Recording => b"REC",
            Transport::Playing => b"PLAY",
            Transport::Queued => b"WAIT",
            Transport::Overdub => b"DUB",
        };
        self.label(4, 0, b"LOOPER", false);
        self.label(80, 0, word, false);
        self.rect(0, 12, WIDTH, 1, true);
        for (index, part) in state.take.parts.iter().enumerate() {
            let top = index as u16 * 13 + 16;
            let name: &[u8] = if index == 0 { b"A" } else { b"B" };
            if state.target == index {
                self.label(3, top, b">", false);
            }
            self.label(12, top, name, false);
            self.label(28, top, source(part), false);
            let pending = state.pending_mute & (1 << index) != 0;
            let status: &[u8] = match state.transport {
                Transport::Recording if state.target == index => b"REC",
                Transport::Queued if state.target == index => b"NEXT",
                Transport::Overdub if state.target == index => b"DUB",
                _ if pending && part.muted => b"PLAY>",
                _ if pending => b"MUTE>",
                _ if part.passes == 0 => b"--",
                _ if part.muted => b"MUTE",
                Transport::Stopped => b"READY",
                _ => b"PLAY",
            };
            self.label(86, top, status, false);
        }
        self.rect(4, 44, 120, 1, true);
        self.rect(4, 49, 120, 1, true);
        self.rect(4, 45, 1, 4, true);
        self.rect(123, 45, 1, 4, true);
        if state.phase > 0 {
            self.rect(6, 46, u32::from(state.phase) * 5 - 1, 2, true);
        }

        let status: &[u8] = if !state.status.is_empty() {
            state.status
        } else {
            match state.transport {
                Transport::Stopped if state.take.length == 0 => b"REC Start  SCENE A B",
                Transport::Stopped => b"PLAY Start   REC Add",
                Transport::Recording => b"REC Loop   STOP Keep",
                Transport::Playing => b"REC Queue   UP DN Mute",
                Transport::Queued => b"REC Cancel",
                Transport::Overdub => b"REC Keep   STOP Drop",
            }
        };
        self.label(4, 52, status, false);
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
    display.rect(0, 0, WIDTH, HEIGHT, false);
    display.looper(state);
    unsafe { gui_publish(0) }
}
