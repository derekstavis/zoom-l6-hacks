//! First-boot setup and the notification overlay, as the device draws them.
//!
//! Observed on the device's firmware in QEMU through its GUI calls:
//!
//! - A device whose settings require setup starts on the Date/Time editor.
//!   Its cursor starts on OK. Down and Up move it over year, month, day,
//!   hour, minute and OK, wrapping. Confirm on a field starts editing it:
//!   the field inverts and its box fills, Up and Down then change the value
//!   and Confirm ends editing. Confirm on OK sets the calendar and opens the
//!   Battery Type choice; confirming an option stores the settings with
//!   setup done, shows "Done!" and returns to the recorder.
//! - Each editor draw clears the cursor box and the values, sets each
//!   value's text and polarity, then draws the values and places the box.
//! - A notification draws its frame and its text lines over the screen. A
//!   one-line message centres its line. The next button press dismisses
//!   it, and nothing else happens for that press; "Done!" also goes at the
//!   next release.
use crate::Error;
use crate::gui::{self, Background, Gui, Widget};
use crate::memory::Guest;
use firmware_api::l6max;

/// Background descriptor field offsets.
const BACKGROUND_LAYER: u32 = 0;
const BACKGROUND_X: u32 = 4;
const BACKGROUND_Y: u32 = 6;
const BACKGROUND_HEIGHT: u32 = 10;

/// The editor's fields: year, month, day, hour, minute.
pub const FIELDS: usize = 5;
/// The cursor position past the fields.
pub const OK: usize = FIELDS;

/// Each field's range.
const RANGES: [(u16, u16); FIELDS] = [(2000, 2099), (1, 12), (1, 31), (0, 23), (0, 59)];
/// The cursor box over each field and OK: x, y, width.
const BOXES: [(u16, u16, u16); FIELDS + 1] = [
    (6, 33, 39),
    (57, 33, 23),
    (95, 33, 23),
    (24, 49, 23),
    (57, 49, 23),
    (85, 49, 24),
];
const BOX_HEIGHT: u16 = 14;

/// The Date/Time editor's state.
#[derive(Clone, Copy, Debug)]
pub struct DateEditor {
    pub values: [u16; FIELDS],
    pub cursor: usize,
    pub editing: bool,
}

impl DateEditor {
    /// The editor showing `time`, or the device's 2025-01-01 00:00.
    pub fn new(time: Option<l6nor::rtc::DateTime>) -> Self {
        let values = time.map_or([2025, 1, 1, 0, 0], |time| {
            [
                time.year,
                u16::from(time.month),
                u16::from(time.day),
                u16::from(time.hour),
                u16::from(time.minute),
            ]
        });
        Self {
            values,
            cursor: OK,
            editing: false,
        }
    }

    /// Up (+1) or Down (-1).
    pub fn step(&mut self, delta: i32) {
        if self.editing {
            let (low, high) = RANGES[self.cursor];
            let span = i32::from(high - low) + 1;
            let value = i32::from(self.values[self.cursor] - low) + delta;
            self.values[self.cursor] = low + value.rem_euclid(span) as u16;
        } else {
            self.cursor = (self.cursor as i32 - delta).rem_euclid(FIELDS as i32 + 1) as usize;
        }
    }

    /// The calendar the editor sets.
    pub fn date_time(&self) -> l6nor::rtc::DateTime {
        let [year, month, day, hour, minute] = self.values;
        l6nor::rtc::DateTime {
            year,
            month: month as u8,
            day: day as u8,
            hour: hour as u8,
            minute: minute as u8,
            second: 0,
        }
    }
}

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

/// Draw the editor; `enter` adds the title, labels and OK's box, as its
/// window's entry does.
pub fn draw_date_editor(
    guest: &mut Guest,
    gui: &mut Gui,
    editor: &DateEditor,
    enter: bool,
) -> Result<(), Error> {
    let cursor = l6max::GUI_BACKGROUND_DATE_CURSOR;
    if enter {
        gui.draw_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
        let title = l6max::GUI_WIDGET_MENU_TITLE;
        gui::set_widget_field(guest, title, Widget::RESOURCE, l6max::GUI_TEXT_DATE_TIME)?;
        gui.draw_widget(guest, title)?;
        for widget in l6max::GUI_WIDGET_DATE_LABELS {
            gui.draw_widget(guest, widget)?;
        }
        gui.draw_background(guest, l6max::GUI_BACKGROUND_DATE_OK)?;
    } else {
        gui.clear_background(guest, cursor)?;
    }
    let ok = l6max::GUI_WIDGET_DATE_OK;
    for widget in l6max::GUI_WIDGET_DATE_FIELDS.into_iter().chain([ok]) {
        gui.clear_widget(guest, widget)?;
    }
    for (field, widget) in l6max::GUI_WIDGET_DATE_FIELDS.into_iter().enumerate() {
        let value = editor.values[field];
        let text = if field == 0 {
            format!("{value:04}")
        } else {
            format!("{value:02}")
        };
        gui::set_widget_text(guest, widget, &units(&text))?;
        let inverted = editor.editing && editor.cursor == field;
        gui::set_widget_field(guest, widget, Widget::POLARITY, u16::from(inverted))?;
        gui.draw_widget(guest, widget)?;
    }
    gui::set_widget_field(guest, ok, Widget::POLARITY, u16::from(editor.cursor == OK))?;
    gui.draw_widget(guest, ok)?;
    let bitmap = match (editor.cursor, editor.editing) {
        (OK, _) => l6max::GUI_BITMAP_DATE_OK_CURSOR,
        (0, false) => l6max::GUI_BITMAP_DATE_YEAR_CURSOR,
        (0, true) => l6max::GUI_BITMAP_DATE_YEAR_EDIT,
        (_, false) => l6max::GUI_BITMAP_DATE_CURSOR,
        (_, true) => l6max::GUI_BITMAP_DATE_EDIT,
    };
    let (x, y, width) = BOXES[editor.cursor];
    gui::set_background_field(guest, cursor, BACKGROUND_LAYER, 0)?;
    gui::set_background_field(guest, cursor, Background::BITMAP, bitmap)?;
    gui::set_background_field(guest, cursor, BACKGROUND_X, x)?;
    gui::set_background_field(guest, cursor, BACKGROUND_Y, y)?;
    gui::set_background_field(guest, cursor, Background::WIDTH, width)?;
    gui::set_background_field(guest, cursor, BACKGROUND_HEIGHT, BOX_HEIGHT)?;
    gui.draw_background(guest, cursor)?;
    gui.publish(guest)
}

/// Clear the editor, as its window leaves.
pub fn clear_date_editor(guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
    gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
    gui.clear_widget(guest, l6max::GUI_WIDGET_MENU_TITLE)?;
    for widget in l6max::GUI_WIDGET_DATE_LABELS
        .into_iter()
        .chain(l6max::GUI_WIDGET_DATE_FIELDS)
        .chain([l6max::GUI_WIDGET_DATE_OK])
    {
        gui.clear_widget(guest, widget)?;
    }
    gui.clear_background(guest, l6max::GUI_BACKGROUND_DATE_CURSOR)?;
    gui.clear_background(guest, l6max::GUI_BACKGROUND_DATE_OK)
}

/// A notification on screen.
#[derive(Clone, Copy, Debug)]
pub struct Notification {
    pub message: u16,
    /// Display cycles left before it goes.
    pub cycles: u64,
}

impl Notification {
    pub fn new(message: u16) -> Self {
        let cycles = l6max::GUI_NOTIFICATION_MS / l6max::GUI_DISPLAY_CYCLE_MS;
        Notification { message, cycles }
    }
}

/// Draw notification `message` over the screen.
pub fn show_notification(guest: &mut Guest, gui: &mut Gui, message: u16) -> Result<(), Error> {
    let unsupported = |lines: usize| Error::Unsupported {
        service: format!("notification {message} with {lines} lines"),
        payload: "the GUI".into(),
    };
    let index = message
        .checked_sub(l6max::GUI_NOTIFICATION_FIRST)
        .ok_or_else(|| unsupported(0))?;
    let first = match message {
        l6max::NOTIFICATION_CARD_REMOVED => l6max::GUI_TEXT_CARD_REMOVED,
        l6max::NOTIFICATION_NEW_CARD => l6max::GUI_TEXT_NEW_CARD,
        _ => l6max::GUI_NOTIFICATION_TEXT_BASE + 3 * index,
    };
    let mut lines = Vec::new();
    for resource in first..first + 3 {
        if gui::text(guest, resource)? != "-" {
            lines.push(resource);
        }
    }
    let (frame, ys): (u16, &[u16]) = match lines.len() {
        1 => (
            l6max::GUI_BACKGROUND_NOTIFICATION,
            &[l6max::GUI_NOTIFICATION_ONE_LINE_Y],
        ),
        2 => (
            l6max::GUI_BACKGROUND_NOTIFICATION,
            &l6max::GUI_NOTIFICATION_TWO_LINE_Y,
        ),
        3 => (
            l6max::GUI_BACKGROUND_NOTIFICATION_TALL,
            &l6max::GUI_NOTIFICATION_THREE_LINE_Y,
        ),
        count => return Err(unsupported(count)),
    };
    gui.draw_background(guest, frame)?;
    for ((resource, y), widget) in lines
        .iter()
        .zip(ys)
        .zip(l6max::GUI_WIDGET_NOTIFICATION_LINES)
    {
        gui::set_widget_field(guest, widget, Widget::RESOURCE, *resource)?;
        gui::set_widget_field(guest, widget, Widget::Y, *y)?;
        gui.draw_widget(guest, widget)?;
    }
    guest.write(l6max::notification_active, &[1])?;
    gui.publish(guest)
}

/// The busy overlay: shown at `shown_ms`, with the spinner step drawn last.
#[derive(Clone, Copy, Debug)]
pub struct BusyOverlay {
    pub shown_ms: u64,
    pub step: Option<u64>,
}

/// Draw the busy overlay's step for `now_ms`, if it changed.
pub fn busy_cycle(
    guest: &mut Guest,
    gui: &mut Gui,
    busy: &mut BusyOverlay,
    now_ms: u64,
) -> Result<(), Error> {
    let Some(elapsed) = now_ms.checked_sub(busy.shown_ms + l6max::GUI_BUSY_FIRST_MS) else {
        return Ok(());
    };
    let step = elapsed / l6max::GUI_BUSY_STEP_MS;
    if busy.step == Some(step) {
        return Ok(());
    }
    let spinner = l6max::GUI_BACKGROUND_BUSY_SPINNER;
    if busy.step.is_none() {
        gui.draw_background(guest, l6max::GUI_BACKGROUND_BUSY_FRAME)?;
    } else {
        gui.clear_background(guest, spinner)?;
    }
    let frame = (step % u64::from(l6max::GUI_BUSY_SPINNER_BITMAPS)) as u16;
    gui::set_background_field(
        guest,
        spinner,
        gui::Background::BITMAP,
        l6max::GUI_BITMAP_BUSY_SPINNER + frame,
    )?;
    gui.draw_background(guest, spinner)?;
    busy.step = Some(step);
    gui.publish(guest)
}

/// Take the busy overlay off the screen.
pub fn busy_hide(guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
    gui.clear_background(guest, l6max::GUI_BACKGROUND_BUSY_FRAME)?;
    gui.clear_background(guest, l6max::GUI_BACKGROUND_BUSY_SPINNER)?;
    gui.publish(guest)
}

/// Take the notification off the screen.
pub fn hide_notification(guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
    for widget in l6max::GUI_WIDGET_NOTIFICATION_LINES {
        gui.clear_widget(guest, widget)?;
    }
    gui.clear_background(guest, l6max::GUI_BACKGROUND_NOTIFICATION)?;
    gui.clear_background(guest, l6max::GUI_BACKGROUND_NOTIFICATION_TALL)?;
    guest.write(l6max::notification_active, &[0])?;
    gui.publish(guest)
}
