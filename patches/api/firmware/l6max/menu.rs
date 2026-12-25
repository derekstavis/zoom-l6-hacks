// Main menu bindings for L6max MAIN 1.10. The trees are `.data` records that
// the firmware initializes at boot; see the menu-loader README for the node
// layout this API relies on.

firmware_functions! {
    /// Main menu window enter callback: installs the menu controller and
    /// renderer, then redraws. Runs on the UI task with no arguments.
    pub unsafe fn menu_window_enter() -> u32, at 0x8003_cfb0;
    /// Runs the installed native menu controller. Command 0 redraws its active node.
    pub unsafe fn menu_controller(command: u32) -> u32, at 0x8003_9798;
    /// Set the active navigation context, depth and node for the main menu.
    pub unsafe fn menu_nav_set(context: u32, depth: u32, node: u32) at 0x8005_6438;
    /// Generic submenu action: pushes the selected child and returns 1.
    pub unsafe fn menu_open_submenu() -> u32, at 0x8003_d278;
    /// Default action and refresh hook; returns 0.
    pub unsafe fn menu_action_none() -> u32, at 0x8003_d080;
    /// System > Display Brightness entry action: opens the choice with the
    /// live brightness selected.
    pub unsafe fn menu_display_brightness_open() -> u32, at 0x8003_7a38;
    /// Display Brightness option action: the option under the cursor
    /// (Dark, Medium, Bright) becomes the live brightness; the next
    /// autosave stores it.
    pub unsafe fn menu_display_brightness_choose() -> u32, at 0x8003_7930;
    /// Bounce > Quick Bounce action: mixes the project's tracks to the next
    /// MASTER file faster than real time, then shows Done. Observed in QEMU.
    pub unsafe fn menu_quick_bounce() -> u32, at 0x8008_7678;
    /// Bounce > Real Time Bounce action: plays the project through while
    /// recording the mix to the next MASTER file. Observed in QEMU.
    pub unsafe fn menu_real_time_bounce() -> u32, at 0x8008_76d8;
    /// Sound Pad > Sound Assign > Sound Pad N action: opens
    /// `GUI_SOUND_ASSIGN_WINDOW` for the pad under the cursor. Observed in
    /// QEMU.
    pub unsafe fn menu_sound_pad_assign() -> u32, at 0x8003_7c08;
    /// System > Firmware action: opens `GUI_FIRMWARE_INFO_WINDOW`.
    /// Observed in QEMU.
    pub unsafe fn menu_firmware_info() -> u32, at 0x8003_7a98;
    /// Main menu USB File Transfer action: opens `GUI_USB_TRANSFER_WINDOW`.
    /// Observed in QEMU.
    pub unsafe fn menu_usb_file_transfer() -> u32, at 0x8003_7a88;
    /// USB Audio Interface > Mode entry action: opens the choice with the
    /// current mode, Stereo Mix or Multi Track, selected. Observed in QEMU.
    pub unsafe fn menu_usb_audio_mode_open() -> u32, at 0x8003_7b20;
    /// Mode option action: the option under the cursor becomes the mode,
    /// and a change restarts the USB device in it
    /// (`USB_AUDIO_INTERFACE_PRODUCT_ID`). Observed in QEMU.
    pub unsafe fn menu_usb_audio_mode_choose() -> u32, at 0x8003_7788;
}

/// The System > Firmware screen: under its banner, the SYSTEM and BOOT
/// versions ("??.??" for none) and the CHECKSUM, then a Firmware Update
/// row. The checksum reads as the MAIN image's byte sum, four hex digits,
/// a dash and its panel image's 32-bit word sum, two; in QEMU, `3A9D-60`
/// for the stock 1.10 images. Observed in QEMU.
pub const GUI_FIRMWARE_INFO_WINDOW: u32 = 0x8020_0344;
/// USB File Transfer: the screen shows `GUI_BACKGROUND_USB_TRANSFER` under
/// its title with `NOTIFICATION_USB_TRANSFER_OPENED`, and
/// `USB_TRANSFER_RESTART_MS` later the USB device starts again as a card
/// reader (`USB_STORAGE_PRODUCT_ID`). Leaving it has not been observed.
/// Observed in QEMU.
pub const GUI_USB_TRANSFER_WINDOW: u32 = 0x8020_030c;
/// From the menu action to `usb_start_initializer`, one QEMU observation.
pub const USB_TRANSFER_RESTART_MS: u64 = 1_319;

/// The Sound Assign file chooser: titled `GUI_TEXT_SOUND_ASSIGN`, it lists
/// `SOUND_ASSIGN_NONE`, then the WAVs in the pad's `SOUND_PAD\PADn` folder,
/// one per row of `GUI_WIDGET_SOUND_ASSIGN_ROWS`, with the menu's title
/// band, highlight and scroll bar. Down and Up move the highlight; Enter
/// assigns the row's file (or none) and returns to the menu, which MENU
/// does without assigning. Observed in QEMU.
pub const GUI_SOUND_ASSIGN_WINDOW: u32 = 0x8020_0328;
pub const SOUND_ASSIGN_NONE: &str = "None Assigned";

/// Window shared by the seven native menu contexts.
pub const GUI_MAIN_MENU_WINDOW: u32 = 0x8020_02f0;

/// Size of one menu node record.
pub const MENU_NODE_LEN: usize = 40;
/// Node field offsets.
pub const MENU_NODE_INDEX: usize = 0x00;
pub const MENU_NODE_FLAGS: usize = 0x04;
pub const MENU_NODE_REQUIRES: usize = 0x08;
pub const MENU_NODE_TITLE: usize = 0x0c;
pub const MENU_NODE_CHILDREN: usize = 0x10;
pub const MENU_NODE_CHILD_COUNT: usize = 0x14;
pub const MENU_NODE_SELECTED: usize = 0x16;
pub const MENU_NODE_SCROLL: usize = 0x18;
pub const MENU_NODE_REFRESH: usize = 0x1c;
pub const MENU_NODE_RESERVED: usize = 0x20;
pub const MENU_NODE_ACTION: usize = 0x24;

/// Flag of a node whose entries are options: confirming one makes it the
/// node's selection, which a mark shows.
pub const MENU_NODE_FLAG_CHOICE: u32 = 0x4;

/// Rows the menu shows at once, and its row pitch in pixels.
pub const MENU_VISIBLE_ROWS: usize = 3;
pub const MENU_ROW_PITCH: u16 = 16;
/// An option row starts right of the current option's mark.
pub const MENU_OPTION_X: u16 = 16;
pub const MENU_OPTION_WIDTH: u16 = 103;

/// `menu_controller` commands: draw the active node whole, clear the
/// menu's backgrounds as its window leaves, go back, move down, move up,
/// confirm.
pub const MENU_COMMAND_DRAW: u32 = 0;
pub const MENU_COMMAND_LEAVE: u32 = 1;
pub const MENU_COMMAND_BACK: u32 = 2;
pub const MENU_COMMAND_DOWN: u32 = 3;
pub const MENU_COMMAND_UP: u32 = 4;
pub const MENU_COMMAND_CONFIRM: u32 = 5;

/// Active menu controller in L6max MAIN 1.10. Up/Down changes the visible
/// row in the controller and the scroll offset in its active node, not the
/// node's saved selection. See the handlers at MAIN offsets 0x397bc/0x397f8.
pub const MENU_CONTROLLER: u32 = 0x805d_b5b0;
pub const MENU_CONTROLLER_CONTEXT: usize = 0x08;
pub const MENU_CONTROLLER_DEPTHS: usize = 0x09;
pub const MENU_CONTROLLER_VISIBLE_ROW: usize = 0x10;
pub const MENU_CONTROLLER_STACKS: usize = 0x14;
pub const MENU_CONTROLLER_CONTEXT_COUNT: usize = 7;
pub const MENU_CONTROLLER_STACK_LEN: usize = 7;

/// The navigation context BOUNCE opens its menu in, and that menu's root:
/// Quick Bounce, then Real Time Bounce.
pub const MENU_CONTEXT_BOUNCE: u32 = 1;
pub const MENU_NODE_BOUNCE: u32 = 0x8020_24cc;

/// The navigation context first boot shows its Battery Type choice in.
pub const MENU_CONTEXT_FIRST_BOOT: u32 = 3;
/// The navigation context the new-card prompt opens SD Card in, and the
/// option its cursor starts on: Quick Test. Traced in QEMU.
pub const MENU_CONTEXT_NEW_CARD: u32 = 4;
pub const MENU_NEW_CARD_SELECTED: u16 = 1;

/// Context 0 nodes that patches can extend.
pub const MENU_NODE_MAIN: u32 = 0x8020_256c;
pub const MENU_NODE_PROJECT: u32 = 0x8020_1750;
pub const MENU_NODE_SOUND_PAD: u32 = 0x8020_17c8;
pub const MENU_NODE_MIXER: u32 = 0x8020_1728;
pub const MENU_NODE_SYSTEM: u32 = 0x8020_17f0;

/// Language 0 text resources: IDs 0..316 (ID 0 is "no text").
pub const GUI_TEXT_RESOURCE_COUNT: usize = 316;

/// Language-0 resource IDs for stock labels reused in patch menus.
pub const MENU_TEXT_LEVEL: u16 = 39;
pub const MENU_TEXT_CANCEL: u16 = 174;

/// menu-loader's language-0 heap block: header, pointers, then lengths.
pub const MENU_TEXT_MAGIC: u32 = 0x4d4c_4452;
pub const MENU_TEXT_CAPACITY: usize = GUI_TEXT_RESOURCE_COUNT + 128;
pub const MENU_TEXT_POINTERS_OFFSET: usize = 16;
pub const MENU_TEXT_LENGTHS_OFFSET: usize = MENU_TEXT_POINTERS_OFFSET + MENU_TEXT_CAPACITY * 4;

/// Look up a custom text resource registered by menu-loader, or return 0.
/// Call on the UI task after the loader has populated the menu.
#[cfg(any(all(target_arch = "arm", target_os = "none"), l6_hle))]
pub unsafe fn menu_text_id(ascii: &[u8]) -> u32 {
    use core::ptr::read_volatile as read;

    use super::gui::{gui_text_lengths_by_language, gui_text_pointers_by_language};
    unsafe {
        let pointers = gui_text_pointers_by_language.read() as *const *const u16;
        let lengths = gui_text_lengths_by_language.read() as *const u16;
        if pointers.is_null()
            || (pointers as usize).checked_add(MENU_TEXT_CAPACITY * 4) != Some(lengths as usize)
        {
            return 0;
        }
        let header = pointers.cast::<u32>().sub(MENU_TEXT_POINTERS_OFFSET / 4);
        if read(header) != MENU_TEXT_MAGIC {
            return 0;
        }
        let end = (read(header.add(1)) as usize).min(MENU_TEXT_CAPACITY);
        for id in GUI_TEXT_RESOURCE_COUNT..end {
            if read(lengths.add(id)) as usize == ascii.len() {
                let text = read(pointers.add(id));
                if !text.is_null()
                    && ascii
                        .iter()
                        .enumerate()
                        .all(|(i, &c)| read(text.add(i)) == c as u16)
                {
                    return id as u32;
                }
            }
        }
        0
    }
}
