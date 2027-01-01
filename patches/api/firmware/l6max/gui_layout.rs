// Stock L6max MAIN 1.10 GUI widget, background, bitmap and text IDs, and the
// timings of the screens that show them. The descriptors themselves are read
// from the image.

#[allow(unused_imports)]
use super::*;

pub const GUI_NOTIFICATION_ONE_LINE_Y: u16 = 31;
/// Where a two-line message moves its lines. Traced for message 24.
pub const GUI_NOTIFICATION_TWO_LINE_Y: [u16; 2] = [23, 39];
/// A three-line message shows on the tall frame, its lines where these
/// put them. Traced for message 29.
pub const GUI_NOTIFICATION_THREE_LINE_Y: [u16; 3] = [18, 31, 44];
/// Measured from show to clear in MAIN 1.10 under QEMU: 26 display cycles.
/// A notification shown while another shows waits in
/// `notification_queue`, and shows as the display cycle clears the other.
pub const GUI_NOTIFICATION_MS: u64 = 2_600;
/// The slots in `notification_queue`.
pub const GUI_NOTIFICATION_QUEUE_LEN: usize = 5;
/// When first-boot setup ends with the Battery Type choice and the card
/// has no system file, this long after the choice startup opens SD Card in
/// `MenuContext::NEW_CARD`, the cursor on Quick Test, and queues
/// `NotificationId::NEW_CARD`. A set-up start with the same card does
/// neither. Observed in QEMU.
pub const SETUP_NEW_CARD_MS: u64 = 850;
/// Startup without a card shows `NotificationId::CARD_REMOVED` this long
/// after reset. Observed in QEMU.
pub const STARTUP_NO_CARD_NOTIFICATION_MS: u64 = 4_185;

pub const GUI_BUSY_SPINNER_BITMAPS: u16 = 15;
pub const GUI_BUSY_FIRST_MS: u64 = 625;
pub const GUI_BUSY_STEP_MS: u64 = 126;

impl TextId {
    /// The stock choice labels of confirmation render type 0, top to bottom.
    pub const CONFIRMATION_CHOICES: [TextId; 2] = [TextId(173), TextId(174)];
    /// The Battery Type choice's title.
    pub const BATTERY_TYPE: Self = Self(101);
    /// The Date/Time editor's title.
    pub const DATE_TIME: Self = Self(89);
    pub const NOTIFICATION_BASE: Self = Self(190);
    pub const CARD_REMOVED: Self = Self(208);
    pub const NEW_CARD: Self = Self(211);
    pub const NO_SD_CARD: Self = Self(8);
    pub const NO_FILE: Self = Self(9);
    /// Shown in the project name field while a bounce runs.
    pub const BOUNCING: Self = Self(140);
    pub const SOUND_ASSIGN_ROWS: [TextId; 2] = [TextId(180), TextId(181)];
    pub const SOUND_ASSIGN: Self = Self(33);
    /// The firmware-update dialog: Execute and Cancel on the menu's rows under
    /// its title, with the installed and offered versions below, as
    /// "1.10 -> 1.15". Execute shows "Please restart." under a picture.
    pub const FIRMWARE_UPDATE: Self = Self(132);
    pub const UPDATE_VERSIONS: Self = Self(133);
    pub const UPDATE_EXECUTE: Self = Self(173);
    pub const FIRMWARE_VALUES: [TextId; 3] = [TextId(128), TextId(129), TextId(130)];
    pub const USB_FILE_TRANSFER: Self = Self(82);
}

impl WidgetId {
    /// Its year, month, day, hour and minute fields, then OK.
    pub const DATE_FIELDS: [WidgetId; 5] = [
        WidgetId(0x18),
        WidgetId(0x19),
        WidgetId(0x1a),
        WidgetId(0x1b),
        WidgetId(0x1c),
    ];
    pub const DATE_OK: Self = Self(0x20);
    /// Its labels and separators.
    pub const DATE_LABELS: [WidgetId; 6] = [
        WidgetId(0x15),
        WidgetId(0x16),
        WidgetId(0x17),
        WidgetId(0x1d),
        WidgetId(0x1e),
        WidgetId(0x1f),
    ];
    /// A notification's frame and its three text lines. `gui_notification_show`
    /// numbers messages from `NotificationId::FIRST`: message `m` shows text
    /// resources `GUI_NOTIFICATION_TEXT_BASE + 3 * (m - GUI_NOTIFICATION_FIRST)`
    /// onwards, one per line; "-" leaves a line empty. A one-line message moves
    /// its line to `GUI_NOTIFICATION_ONE_LINE_Y`. Traced for messages 8, 15 and
    /// 33. A notification stays for `GUI_NOTIFICATION_MS`; a button press while
    /// it shows takes it away and goes no further.
    pub const NOTIFICATION_LINES: [WidgetId; 3] = [WidgetId(0x3a), WidgetId(0x3b), WidgetId(0x3c)];
    pub const PROJECT_NAME: Self = Self(4);
    pub const COUNTER: Self = Self(5);
    pub const REMAINING: Self = Self(6);
    /// The menu's title, drawn on its title band.
    pub const MENU_TITLE: Self = Self(7);
    /// The menu's three visible rows, top to bottom.
    pub const MENU_ROWS: [WidgetId; 3] = [WidgetId(8), WidgetId(9), WidgetId(10)];
    /// The Sound Assign chooser's rows, with their text buffers, and its title.
    pub const SOUND_ASSIGN_ROWS: [WidgetId; 2] = [WidgetId(11), WidgetId(12)];
    pub const UPDATE_VERSIONS: Self = Self(0x34);
    pub const UPDATE_RESTART: Self = Self(0x35);
    /// The System > Firmware screen: label, colon and value widgets for the
    /// SYSTEM, BOOT and CHECKSUM lines, with the values' text buffers, and the
    /// Firmware Update row, on their backgrounds.
    pub const FIRMWARE_LINES: [[WidgetId; 3]; 3] = [
        [WidgetId(0x2a), WidgetId(0x2b), WidgetId(0x2c)],
        [WidgetId(0x2d), WidgetId(0x2e), WidgetId(0x2f)],
        [WidgetId(0x30), WidgetId(0x31), WidgetId(0x32)],
    ];
    pub const FIRMWARE_UPDATE_ROW: Self = Self(0x33);
}

impl BackgroundId {
    /// The cursor's box, which the editor places on the selected field; and
    /// the box OK starts in.
    pub const DATE_CURSOR: Self = Self(0x22);
    pub const DATE_OK: Self = Self(0x23);
    pub const NOTIFICATION: Self = Self(0x2c);
    pub const NOTIFICATION_TALL: Self = Self(0x2d);
    /// `gui_busy_overlay_show` draws a frame and a spinner over the screen
    /// from `GUI_BUSY_FIRST_MS` after it is called; the spinner shows its next
    /// bitmap every `GUI_BUSY_STEP_MS`, through `GUI_BUSY_SPINNER_BITMAPS`
    /// bitmaps from `BitmapId::BUSY_SPINNER` and round again. Hiding clears
    /// both. Measured in MAIN 1.10 under QEMU.
    pub const BUSY_FRAME: Self = Self(0x2e);
    pub const BUSY_SPINNER: Self = Self(0x2f);
    pub const UPDATE_PICTURE: Self = Self(0x19);
    pub const FIRMWARE_BANNER: Self = Self(0x17);
    pub const FIRMWARE_UPDATE_ROW: Self = Self(0x18);
    /// The USB File Transfer screen: its picture under the menu title band,
    /// whose title widget shows `TextId::USB_FILE_TRANSFER`.
    pub const USB_TRANSFER: Self = Self(0x1c);
    pub const BATTERY: Self = Self(4);
    pub const TITLE_BAND: Self = Self(5);
    pub const PROJECT_ICON: Self = Self(6);
    pub const TRANSPORT: Self = Self(7);
    pub const PROGRESS: Self = Self(8);
    pub const PROGRESS_FRAME: Self = Self(9);
    /// The menu's title band.
    pub const MENU_TITLE_BAND: Self = Self(10);
    /// The bar behind the selected menu row.
    pub const MENU_HIGHLIGHT: Self = Self(11);
    /// The mark beside an option list's current option.
    pub const MENU_CHECK: Self = Self(12);
    /// The menu's scroll bar.
    pub const MENU_SCROLL_BAR: Self = Self(13);
}

impl BitmapId {
    /// The cursor's bitmaps: an outline over a field, filled while it is
    /// edited; the year's are wider.
    pub const DATE_CURSOR: Self = Self(80);
    pub const DATE_EDIT: Self = Self(83);
    pub const DATE_YEAR_CURSOR: Self = Self(85);
    pub const DATE_YEAR_EDIT: Self = Self(84);
    pub const DATE_OK_CURSOR: Self = Self(82);
    pub const BUSY_SPINNER: Self = Self(49);
    /// The transport icon's bitmaps.
    pub const STOP: Self = Self(44);
    pub const RECORD: Self = Self(42);
    pub const PLAY: Self = Self(41);
    /// The current option's mark on and off the highlight.
    pub const MENU_CHECK_SELECTED: Self = Self(26);
    pub const MENU_CHECK: Self = Self(27);
}

impl NotificationId {
    pub const FIRST: Self = Self(2);
    /// `gui_notification_show` messages.
    pub const NO_SD_CARD: Self = Self(8);
    /// Shown as the card is removed: one line, text resource
    /// `TextId::CARD_REMOVED`, not the resource the numbering rule gives.
    /// Traced in QEMU.
    pub const CARD_REMOVED: Self = Self(9);
    /// "New card detected" over "Test the card?": text resources from
    /// `TextId::NEW_CARD`, not where the numbering rule puts them. Traced in
    /// QEMU.
    pub const NEW_CARD: Self = Self(10);
    pub const DONE: Self = Self(15);
    pub const NO_UNDO_HISTORY: Self = Self(33);
    /// "Goodbye!" over "See You!", as the device powers off.
    pub const GOODBYE: Self = Self(24);
    /// Shown as USB File Transfer opens. Traced in QEMU.
    pub const USB_TRANSFER_OPENED: Self = Self(29);
    /// Shown as a USB host connects, in normal mode and in USB File Transfer.
    /// Traced in QEMU.
    pub const USB_HOST_CONNECTED: Self = Self(27);
}
