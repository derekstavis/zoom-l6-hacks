// Stock L6max MAIN 1.10 GUI descriptors and text resources that host tools
// lay out without firmware. Each value is what the display shows: where an
// element is drawn, on which layer, with which font, bitmap or text. With
// firmware, l6-host-hle checks every entry against the image.

use super::menu::{MENU_TEXT_CANCEL, MENU_TEXT_LEVEL};

/// A text widget descriptor (`gui_widget_table` entry).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StockWidget {
    pub id: u16,
    pub layer: u16,
    /// 0 draws white ink, nonzero black.
    pub polarity: u16,
    /// The text resource it shows.
    pub resource: u16,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub font: u16,
    /// 0 left, 1 centered, 2 right.
    pub align: u8,
    /// 0 clips; 1 scrolls once activated; 2 scrolls at once.
    pub overflow: u8,
}

/// A background descriptor (`gui_background_table` entry): a bitmap placed
/// on a layer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StockBackground {
    pub id: u16,
    pub layer: u16,
    pub bitmap: u16,
    pub x: u16,
    pub y: u16,
    pub width: u16,
    pub height: u16,
}

/// A language 0 text resource. `text` is its stock content, or empty for a
/// buffer whose stock content is a placeholder; `capacity` is its length in
/// UTF-16 units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StockText {
    pub id: u16,
    pub text: &'static str,
    pub capacity: u16,
}

impl StockText {
    const fn fixed(id: u16, text: &'static str) -> Self {
        Self {
            id,
            text,
            capacity: text.len() as u16,
        }
    }
    const fn buffer(id: u16, capacity: u16) -> Self {
        Self {
            id,
            text: "",
            capacity,
        }
    }
}

/// Text resources the stock screens and patches use.
pub const STOCK_TEXT: &[StockText] = &[
    // Recorder screen: project name, counter, remaining time, statuses.
    StockText::buffer(5, 255),
    StockText::fixed(6, "00:00:00"),
    StockText::fixed(7, "/00:00:00"),
    StockText::fixed(8, "No SD Card"),
    StockText::fixed(9, "No File"),
    // The main menu's title.
    StockText::fixed(10, "Menu"),
    StockText::fixed(MENU_TEXT_LEVEL, "Level"),
    StockText::fixed(MENU_TEXT_CANCEL, "Cancel"),
    // The Date/Time editor: title, labels, the five fields and OK.
    StockText::fixed(GUI_TEXT_DATE_TIME, "Date/Time"),
    StockText::fixed(90, "Year"),
    StockText::fixed(91, "Month"),
    StockText::fixed(92, "Day"),
    StockText::fixed(93, "2025"),
    StockText::fixed(94, "01"),
    StockText::fixed(95, "01"),
    StockText::fixed(96, "00"),
    StockText::fixed(97, "00"),
    StockText::fixed(98, "/"),
    StockText::fixed(99, ":"),
    StockText::fixed(100, "OK"),
    // The Battery Type choice.
    StockText::fixed(GUI_TEXT_BATTERY_TYPE, "Battery Type"),
    StockText::fixed(102, "Alkaline"),
    StockText::fixed(103, "Ni-MH"),
    StockText::fixed(104, "Lithium"),
    // The Bounce menu, and the recorder screen while a bounce runs.
    StockText::fixed(GUI_TEXT_SOUND_ASSIGN, "Sound Assign"),
    StockText::fixed(GUI_TEXT_FIRMWARE_UPDATE, "Firmware Update"),
    StockText::buffer(GUI_TEXT_UPDATE_VERSIONS, 14),
    StockText::fixed(134, "Please restart."),
    StockText::fixed(124, "SYSTEM"),
    StockText::fixed(125, "BOOT"),
    StockText::fixed(127, "CHECKSUM"),
    StockText::fixed(131, ":"),
    StockText::buffer(128, 5),
    StockText::buffer(129, 5),
    StockText::buffer(130, 7),
    StockText::fixed(GUI_TEXT_UPDATE_EXECUTE, "Execute"),
    StockText::buffer(180, 255),
    StockText::buffer(181, 255),
    StockText::fixed(139, "Bounce"),
    StockText::fixed(GUI_TEXT_BOUNCING, "BOUNCE..."),
    StockText::fixed(141, "Quick Bounce"),
    StockText::fixed(142, "Real Time Bounce"),
    // Notifications the HLE shows: three lines each, "-" for none.
    StockText::fixed(208, "No SD Card!"),
    StockText::fixed(209, "-"),
    StockText::fixed(210, "-"),
    StockText::fixed(GUI_TEXT_NEW_CARD, "New card detected"),
    StockText::fixed(212, "Test the card?"),
    StockText::fixed(213, "-"),
    StockText::fixed(229, "Done!"),
    StockText::fixed(230, "-"),
    StockText::fixed(231, "-"),
    StockText::fixed(283, "No Undo History!"),
    StockText::fixed(284, "-"),
    StockText::fixed(285, "-"),
];

/// The Battery Type choice's title.
pub const GUI_TEXT_BATTERY_TYPE: u16 = 101;
/// The Date/Time editor's title.
pub const GUI_TEXT_DATE_TIME: u16 = 89;
/// Its year, month, day, hour and minute fields, then OK.
pub const GUI_WIDGET_DATE_FIELDS: [u16; 5] = [0x18, 0x19, 0x1a, 0x1b, 0x1c];
pub const GUI_WIDGET_DATE_OK: u16 = 0x20;
/// Its labels and separators.
pub const GUI_WIDGET_DATE_LABELS: [u16; 6] = [0x15, 0x16, 0x17, 0x1d, 0x1e, 0x1f];
/// The cursor's box, which the editor places on the selected field; and
/// the box OK starts in.
pub const GUI_BACKGROUND_DATE_CURSOR: u16 = 0x22;
pub const GUI_BACKGROUND_DATE_OK: u16 = 0x23;
/// The cursor's bitmaps: an outline over a field, filled while it is
/// edited; the year's are wider.
pub const GUI_BITMAP_DATE_CURSOR: u16 = 80;
pub const GUI_BITMAP_DATE_EDIT: u16 = 83;
pub const GUI_BITMAP_DATE_YEAR_CURSOR: u16 = 85;
pub const GUI_BITMAP_DATE_YEAR_EDIT: u16 = 84;
pub const GUI_BITMAP_DATE_OK_CURSOR: u16 = 82;

/// A notification's frame and its three text lines. `gui_notification_show`
/// numbers messages from `GUI_NOTIFICATION_FIRST`: message `m` shows text
/// resources `GUI_NOTIFICATION_TEXT_BASE + 3 * (m - GUI_NOTIFICATION_FIRST)`
/// onwards, one per line; "-" leaves a line empty. A one-line message moves
/// its line to `GUI_NOTIFICATION_ONE_LINE_Y`. Traced for messages 8, 15 and
/// 33. A notification stays for `GUI_NOTIFICATION_MS`; a button press while
/// it shows takes it away and goes no further.
pub const GUI_WIDGET_NOTIFICATION_LINES: [u16; 3] = [0x3a, 0x3b, 0x3c];
pub const GUI_BACKGROUND_NOTIFICATION: u16 = 0x2c;
pub const GUI_BACKGROUND_NOTIFICATION_TALL: u16 = 0x2d;
pub const GUI_NOTIFICATION_TEXT_BASE: u16 = 190;
pub const GUI_NOTIFICATION_ONE_LINE_Y: u16 = 31;
/// Where a two-line message moves its lines. Traced for message 24.
pub const GUI_NOTIFICATION_TWO_LINE_Y: [u16; 2] = [23, 39];
/// A three-line message shows on the tall frame, its lines where these
/// put them. Traced for message 29.
pub const GUI_NOTIFICATION_THREE_LINE_Y: [u16; 3] = [18, 31, 44];
pub const GUI_NOTIFICATION_FIRST: u16 = 2;
/// Measured from show to clear in MAIN 1.10 under QEMU: 26 display cycles.
/// A notification shown while another shows waits in
/// `notification_queue`, and shows as the display cycle clears the other.
pub const GUI_NOTIFICATION_MS: u64 = 2_600;
/// The slots in `notification_queue`.
pub const GUI_NOTIFICATION_QUEUE_LEN: usize = 5;
/// `gui_notification_show` messages.
pub const NOTIFICATION_NO_SD_CARD: u16 = 8;
/// Shown as the card is removed: one line, text resource
/// `GUI_TEXT_CARD_REMOVED`, not the resource the numbering rule gives.
/// Traced in QEMU.
pub const NOTIFICATION_CARD_REMOVED: u16 = 9;
pub const GUI_TEXT_CARD_REMOVED: u16 = 208;
/// "New card detected" over "Test the card?": text resources from
/// `GUI_TEXT_NEW_CARD`, not where the numbering rule puts them. Traced in
/// QEMU.
pub const NOTIFICATION_NEW_CARD: u16 = 10;
pub const GUI_TEXT_NEW_CARD: u16 = 211;
/// When first-boot setup ends with the Battery Type choice and the card
/// has no system file, this long after the choice startup opens SD Card in
/// `MENU_CONTEXT_NEW_CARD`, the cursor on Quick Test, and queues
/// `NOTIFICATION_NEW_CARD`. A set-up start with the same card does
/// neither. Observed in QEMU.
pub const SETUP_NEW_CARD_MS: u64 = 850;
/// Startup without a card shows `NOTIFICATION_CARD_REMOVED` this long
/// after reset. Observed in QEMU.
pub const STARTUP_NO_CARD_NOTIFICATION_MS: u64 = 4_185;
pub const NOTIFICATION_DONE: u16 = 15;
pub const NOTIFICATION_NO_UNDO_HISTORY: u16 = 33;
/// "Goodbye!" over "See You!", as the device powers off.
pub const NOTIFICATION_GOODBYE: u16 = 24;
/// Shown as USB File Transfer opens. Traced in QEMU.
pub const NOTIFICATION_USB_TRANSFER_OPENED: u16 = 29;
/// Shown as a USB host connects, in normal mode and in USB File Transfer.
/// Traced in QEMU.
pub const NOTIFICATION_USB_HOST_CONNECTED: u16 = 27;

/// `gui_busy_overlay_show` draws a frame and a spinner over the screen
/// from `GUI_BUSY_FIRST_MS` after it is called; the spinner shows its next
/// bitmap every `GUI_BUSY_STEP_MS`, through `GUI_BUSY_SPINNER_BITMAPS`
/// bitmaps from `GUI_BITMAP_BUSY_SPINNER` and round again. Hiding clears
/// both. Measured in MAIN 1.10 under QEMU.
pub const GUI_BACKGROUND_BUSY_FRAME: u16 = 0x2e;
pub const GUI_BACKGROUND_BUSY_SPINNER: u16 = 0x2f;
pub const GUI_BITMAP_BUSY_SPINNER: u16 = 49;
pub const GUI_BUSY_SPINNER_BITMAPS: u16 = 15;
pub const GUI_BUSY_FIRST_MS: u64 = 625;
pub const GUI_BUSY_STEP_MS: u64 = 126;

pub const GUI_WIDGET_PROJECT_NAME: u16 = 4;
pub const GUI_WIDGET_COUNTER: u16 = 5;
pub const GUI_WIDGET_REMAINING: u16 = 6;
pub const GUI_TEXT_NO_SD_CARD: u16 = 8;
pub const GUI_TEXT_NO_FILE: u16 = 9;
/// Shown in the project name field while a bounce runs.
pub const GUI_TEXT_BOUNCING: u16 = 140;

/// The menu's title, drawn on its title band.
pub const GUI_WIDGET_MENU_TITLE: u16 = 7;
/// The menu's three visible rows, top to bottom.
pub const GUI_WIDGET_MENU_ROWS: [u16; 3] = [8, 9, 10];
/// The Sound Assign chooser's rows, with their text buffers, and its title.
pub const GUI_WIDGET_SOUND_ASSIGN_ROWS: [u16; 2] = [11, 12];
pub const GUI_TEXT_SOUND_ASSIGN_ROWS: [u16; 2] = [180, 181];
pub const GUI_TEXT_SOUND_ASSIGN: u16 = 33;

/// The firmware-update dialog: Execute and Cancel on the menu's rows under
/// its title, with the installed and offered versions below, as
/// "1.10 -> 1.15". Execute shows "Please restart." under a picture.
pub const GUI_TEXT_FIRMWARE_UPDATE: u16 = 132;
pub const GUI_TEXT_UPDATE_VERSIONS: u16 = 133;
pub const GUI_TEXT_UPDATE_EXECUTE: u16 = 173;
pub const GUI_WIDGET_UPDATE_VERSIONS: u16 = 0x34;
pub const GUI_WIDGET_UPDATE_RESTART: u16 = 0x35;
pub const GUI_BACKGROUND_UPDATE_PICTURE: u16 = 0x19;

/// The System > Firmware screen: label, colon and value widgets for the
/// SYSTEM, BOOT and CHECKSUM lines, with the values' text buffers, and the
/// Firmware Update row, on their backgrounds.
pub const GUI_WIDGET_FIRMWARE_LINES: [[u16; 3]; 3] =
    [[0x2a, 0x2b, 0x2c], [0x2d, 0x2e, 0x2f], [0x30, 0x31, 0x32]];
pub const GUI_TEXT_FIRMWARE_VALUES: [u16; 3] = [128, 129, 130];
pub const GUI_WIDGET_FIRMWARE_UPDATE_ROW: u16 = 0x33;
pub const GUI_BACKGROUND_FIRMWARE_BANNER: u16 = 0x17;
pub const GUI_BACKGROUND_FIRMWARE_UPDATE_ROW: u16 = 0x18;

/// The USB File Transfer screen: its picture under the menu title band,
/// whose title widget shows `GUI_TEXT_USB_FILE_TRANSFER`.
pub const GUI_BACKGROUND_USB_TRANSFER: u16 = 0x1c;
pub const GUI_TEXT_USB_FILE_TRANSFER: u16 = 82;

const fn firmware_widget(id: u16, resource: u16, x: u16, y: u16, width: u16) -> StockWidget {
    StockWidget {
        id,
        layer: 1,
        polarity: 0,
        resource,
        x,
        y,
        width,
        font: 2,
        align: 0,
        overflow: 0,
    }
}

const fn menu_row(id: u16, y: u16) -> StockWidget {
    StockWidget {
        id,
        layer: 1,
        polarity: 0,
        resource: 0,
        x: 3,
        y,
        width: 116,
        font: 1,
        align: 0,
        overflow: 1,
    }
}

/// Widgets of the recorder screen and the menu.
pub const STOCK_WIDGETS: &[StockWidget] = &[
    StockWidget {
        id: 4,
        layer: 2,
        polarity: 1,
        resource: 5,
        x: 16,
        y: 1,
        width: 97,
        font: 1,
        align: 0,
        overflow: 0,
    },
    StockWidget {
        id: 5,
        layer: 1,
        polarity: 0,
        resource: 6,
        x: 16,
        y: 18,
        width: 112,
        font: 4,
        align: 0,
        overflow: 0,
    },
    StockWidget {
        id: 6,
        layer: 1,
        polarity: 0,
        resource: 7,
        x: 73,
        y: 49,
        width: 54,
        font: 1,
        align: 0,
        overflow: 0,
    },
    StockWidget {
        id: GUI_WIDGET_MENU_TITLE,
        layer: 1,
        polarity: 0,
        resource: 10,
        x: 1,
        y: 1,
        width: 126,
        font: 1,
        align: 1,
        overflow: 2,
    },
    menu_row(8, 18),
    menu_row(9, 34),
    menu_row(10, 50),
    StockWidget {
        resource: 180,
        ..menu_row(11, 18)
    },
    StockWidget {
        resource: 181,
        ..menu_row(12, 34)
    },
    date_widget(0x15, 90, 12, 18, 32),
    date_widget(0x16, 91, 51, 18, 40),
    date_widget(0x17, 92, 95, 18, 24),
    date_widget(0x18, 93, 10, 34, 32),
    date_widget(0x19, 94, 61, 34, 16),
    date_widget(0x1a, 95, 99, 34, 16),
    date_widget(0x1b, 96, 28, 50, 16),
    date_widget(0x1c, 97, 61, 50, 16),
    date_widget(0x1d, 98, 47, 34, 7),
    date_widget(0x1e, 98, 84, 34, 7),
    date_widget(0x1f, 99, 50, 50, 5),
    date_widget(GUI_WIDGET_DATE_OK, 100, 90, 50, 16),
    notification_line(0x3a, 18),
    notification_line(0x3b, 31),
    notification_line(0x3c, 44),
    firmware_widget(0x2a, 124, 3, 13, 60),
    firmware_widget(0x2b, 131, 62, 13, 6),
    firmware_widget(0x2c, 128, 75, 13, 50),
    firmware_widget(0x2d, 125, 3, 25, 60),
    firmware_widget(0x2e, 131, 62, 25, 6),
    firmware_widget(0x2f, 129, 75, 25, 50),
    firmware_widget(0x30, 127, 3, 37, 60),
    firmware_widget(0x31, 131, 62, 37, 6),
    firmware_widget(0x32, 130, 75, 37, 50),
    StockWidget {
        align: 1,
        ..firmware_widget(
            GUI_WIDGET_FIRMWARE_UPDATE_ROW,
            GUI_TEXT_FIRMWARE_UPDATE,
            0,
            51,
            128,
        )
    },
    StockWidget {
        id: GUI_WIDGET_UPDATE_VERSIONS,
        layer: 1,
        polarity: 0,
        resource: GUI_TEXT_UPDATE_VERSIONS,
        x: 0,
        y: 50,
        width: 128,
        font: 1,
        align: 1,
        overflow: 0,
    },
    StockWidget {
        id: GUI_WIDGET_UPDATE_RESTART,
        layer: 0,
        polarity: 0,
        resource: 134,
        x: 0,
        y: 51,
        width: 128,
        font: 1,
        align: 1,
        overflow: 0,
    },
];

const fn date_widget(id: u16, resource: u16, x: u16, y: u16, width: u16) -> StockWidget {
    StockWidget {
        id,
        layer: 1,
        polarity: 0,
        resource,
        x,
        y,
        width,
        font: 1,
        align: 1,
        overflow: 0,
    }
}

const fn notification_line(id: u16, y: u16) -> StockWidget {
    StockWidget {
        id,
        layer: 6,
        polarity: 0,
        resource: 0,
        x: 9,
        y,
        width: 110,
        font: 2,
        align: 1,
        overflow: 0,
    }
}

pub const GUI_BACKGROUND_BATTERY: u16 = 4;
pub const GUI_BACKGROUND_TITLE_BAND: u16 = 5;
pub const GUI_BACKGROUND_PROJECT_ICON: u16 = 6;
pub const GUI_BACKGROUND_TRANSPORT: u16 = 7;
pub const GUI_BACKGROUND_PROGRESS: u16 = 8;
pub const GUI_BACKGROUND_PROGRESS_FRAME: u16 = 9;
/// The transport icon's bitmaps.
pub const GUI_BITMAP_STOP: u16 = 44;
pub const GUI_BITMAP_RECORD: u16 = 42;
pub const GUI_BITMAP_PLAY: u16 = 41;

/// The menu's title band.
pub const GUI_BACKGROUND_MENU_TITLE_BAND: u16 = 10;
/// The bar behind the selected menu row.
pub const GUI_BACKGROUND_MENU_HIGHLIGHT: u16 = 11;
/// The mark beside an option list's current option.
pub const GUI_BACKGROUND_MENU_CHECK: u16 = 12;
/// The menu's scroll bar.
pub const GUI_BACKGROUND_MENU_SCROLL_BAR: u16 = 13;
/// The current option's mark on and off the highlight.
pub const GUI_BITMAP_MENU_CHECK_SELECTED: u16 = 26;
pub const GUI_BITMAP_MENU_CHECK: u16 = 27;

/// Backgrounds of the recorder screen and the menu.
pub const STOCK_BACKGROUNDS: &[StockBackground] = &[
    StockBackground {
        id: 4,
        layer: 2,
        bitmap: 5,
        x: 114,
        y: 2,
        width: 13,
        height: 10,
    },
    StockBackground {
        id: 5,
        layer: 0,
        bitmap: 94,
        x: 0,
        y: 0,
        width: 128,
        height: 14,
    },
    StockBackground {
        id: 6,
        layer: 1,
        bitmap: 15,
        x: 2,
        y: 2,
        width: 9,
        height: 10,
    },
    StockBackground {
        id: 7,
        layer: 1,
        bitmap: 44,
        x: 0,
        y: 25,
        width: 13,
        height: 13,
    },
    StockBackground {
        id: 8,
        layer: 1,
        bitmap: 92,
        x: 2,
        y: 54,
        width: 67,
        height: 2,
    },
    StockBackground {
        id: 9,
        layer: 0,
        bitmap: 93,
        x: 1,
        y: 53,
        width: 69,
        height: 4,
    },
    StockBackground {
        id: GUI_BACKGROUND_MENU_TITLE_BAND,
        layer: 0,
        bitmap: 28,
        x: 0,
        y: 0,
        width: 128,
        height: 15,
    },
    StockBackground {
        id: GUI_BACKGROUND_MENU_HIGHLIGHT,
        layer: 0,
        bitmap: 30,
        x: 1,
        y: 16,
        width: 120,
        height: 16,
    },
    StockBackground {
        id: GUI_BACKGROUND_MENU_CHECK,
        layer: 1,
        bitmap: GUI_BITMAP_MENU_CHECK_SELECTED,
        x: 3,
        y: 18,
        width: 10,
        height: 10,
    },
    StockBackground {
        id: GUI_BACKGROUND_MENU_SCROLL_BAR,
        layer: 3,
        bitmap: 29,
        x: 124,
        y: 16,
        width: 3,
        height: 48,
    },
    // The editor sets every field of the cursor's box before drawing it.
    StockBackground {
        id: GUI_BACKGROUND_DATE_CURSOR,
        layer: 0,
        bitmap: 0,
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    },
    StockBackground {
        id: GUI_BACKGROUND_DATE_OK,
        layer: 1,
        bitmap: 81,
        x: 85,
        y: 49,
        width: 24,
        height: 14,
    },
    StockBackground {
        id: GUI_BACKGROUND_NOTIFICATION,
        layer: 5,
        bitmap: 35,
        x: 7,
        y: 11,
        width: 114,
        height: 44,
    },
    StockBackground {
        id: GUI_BACKGROUND_BUSY_FRAME,
        layer: 7,
        bitmap: 37,
        x: 48,
        y: 21,
        width: 32,
        height: 32,
    },
    StockBackground {
        id: GUI_BACKGROUND_BUSY_SPINNER,
        layer: 8,
        // Each step sets its bitmap.
        bitmap: 0,
        x: 55,
        y: 28,
        width: 18,
        height: 18,
    },
    StockBackground {
        id: GUI_BACKGROUND_NOTIFICATION_TALL,
        layer: 5,
        bitmap: 36,
        x: 7,
        y: 7,
        width: 114,
        height: 52,
    },
    StockBackground {
        id: GUI_BACKGROUND_UPDATE_PICTURE,
        layer: 0,
        bitmap: 38,
        x: 24,
        y: 17,
        width: 80,
        height: 32,
    },
    StockBackground {
        id: GUI_BACKGROUND_FIRMWARE_BANNER,
        layer: 0,
        bitmap: 96,
        x: 0,
        y: 0,
        width: 128,
        height: 14,
    },
    StockBackground {
        id: GUI_BACKGROUND_FIRMWARE_UPDATE_ROW,
        layer: 0,
        bitmap: 17,
        x: 3,
        y: 50,
        width: 122,
        height: 14,
    },
    StockBackground {
        id: GUI_BACKGROUND_USB_TRANSFER,
        layer: 0,
        bitmap: 16,
        x: 3,
        y: 22,
        width: 122,
        height: 34,
    },
];
