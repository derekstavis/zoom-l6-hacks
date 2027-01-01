// Main menu bindings for L6max MAIN 1.10. The trees are `.data` records that
// the firmware initializes at boot; see the menu-loader README for the node
// layout this API relies on.

#[allow(unused_imports)]
use super::*;

firmware_functions! {
    /// Main menu window enter callback: installs the menu controller and
    /// renderer, then redraws. Runs on the UI task with no arguments.
    pub unsafe fn menu_window_enter() -> u32, at 0x8003_cfb0;
    /// Runs the installed native menu controller. Command 0 redraws its active node.
    pub unsafe fn menu_controller(command: MenuCommand) -> u32, at 0x8003_9798;
    /// Set the active navigation context, depth and node for the main menu.
    pub unsafe fn menu_nav_set(context: MenuContext, depth: u32, node: *const MenuNode) at 0x8005_6438;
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
    /// `gui_sound_assign_window` for the pad under the cursor. Observed in
    /// QEMU.
    pub unsafe fn menu_sound_pad_assign() -> u32, at 0x8003_7c08;
    /// System > Firmware action: opens `gui_firmware_info_window`.
    /// Observed in QEMU.
    pub unsafe fn menu_firmware_info() -> u32, at 0x8003_7a98;
    /// Main menu USB File Transfer action: opens `gui_usb_transfer_window`.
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

firmware_variables! {
    /// The System > Firmware screen: under its banner, the SYSTEM and BOOT
    /// versions ("??.??" for none) and the CHECKSUM, then a Firmware Update
    /// row. The checksum reads as the MAIN image's byte sum, four hex digits,
    /// a dash and its panel image's 32-bit word sum, two; in QEMU, `3A9D-60`
    /// for the stock 1.10 images. Observed in QEMU.
    pub gui_firmware_info_window: Window, at 0x8020_0344;
}
firmware_variables! {
    /// USB File Transfer: the screen shows `BackgroundId::USB_TRANSFER` under
    /// its title with `NotificationId::USB_TRANSFER_OPENED`, and
    /// `USB_TRANSFER_RESTART_MS` later the USB device starts again as a card
    /// reader (`USB_STORAGE_PRODUCT_ID`). Leaving it has not been observed.
    /// Observed in QEMU.
    pub gui_usb_transfer_window: Window, at 0x8020_030c;
}
/// From the menu action to `usb_start_initializer`, one QEMU observation.
pub const USB_TRANSFER_RESTART_MS: u64 = 1_319;

firmware_variables! {
    /// The Sound Assign file chooser: titled `TextId::SOUND_ASSIGN`, it lists
    /// `SOUND_ASSIGN_NONE`, then the WAVs in the pad's `SOUND_PAD\PADn` folder,
    /// one per row of `WidgetId::SOUND_ASSIGN_ROWS`, with the menu's title
    /// band, highlight and scroll bar. Down and Up move the highlight; Enter
    /// assigns the row's file (or none) and returns to the menu, which MENU
    /// does without assigning. Observed in QEMU.
    pub gui_sound_assign_window: Window, at 0x8020_0328;
}
pub const SOUND_ASSIGN_NONE: &str = "None Assigned";

firmware_variables! {
    /// Window shared by the seven native menu contexts.
    pub gui_main_menu_window: Window, at 0x8020_02f0;
}

/// A menu node's action or refresh callback.
pub type MenuAction = unsafe extern "C" fn() -> u32;

/// A menu node record.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MenuNode {
    pub index: u32,
    pub flags: u32,
    pub requires: u32,
    /// Its title's text resource.
    pub title: u16,
    pub title_padding: u16,
    /// Its `child_count` children.
    pub children: Ptr<Ptr<MenuNode>>,
    pub child_count: u16,
    pub selected: u16,
    pub scroll: u16,
    pub scroll_padding: u16,
    pub refresh: Callback<MenuAction>,
    /// The stock no-op action, in every stock node.
    pub reserved: Callback<MenuAction>,
    pub action: Callback<MenuAction>,
}

/// Size of one menu node record.
pub const MENU_NODE_LEN: usize = 40;
const _: () = assert!(core::mem::size_of::<MenuNode>() == MENU_NODE_LEN);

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
#[repr(u32)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuCommand {
    Draw = 0,
    Leave = 1,
    Back = 2,
    Down = 3,
    Up = 4,
    Confirm = 5,
}

pub const MENU_CONTROLLER_CONTEXT_COUNT: usize = 7;
pub const MENU_CONTROLLER_STACK_LEN: usize = 7;

/// The menu controller. Up/Down changes the visible row in the controller
/// and the scroll offset in its active node, not the node's saved
/// selection. See the handlers at MAIN offsets 0x397bc/0x397f8.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct MenuController {
    pub reserved: [u8; 8],
    /// The active `MenuContext`.
    pub context: u8,
    /// Each context's depth in its stack.
    pub depths: [u8; MENU_CONTROLLER_CONTEXT_COUNT],
    pub visible_row: u16,
    pub visible_row_padding: [u8; 2],
    /// Each context's stack of nodes, root first.
    pub stacks: [[Ptr<MenuNode>; MENU_CONTROLLER_STACK_LEN]; MENU_CONTROLLER_CONTEXT_COUNT],
}

const _: () = {
    assert!(core::mem::offset_of!(MenuController, context) == 0x08);
    assert!(core::mem::offset_of!(MenuController, depths) == 0x09);
    assert!(core::mem::offset_of!(MenuController, visible_row) == 0x10);
    assert!(core::mem::offset_of!(MenuController, stacks) == 0x14);
};

/// A menu navigation context. A newtype rather than an enum: the
/// controller has seven and this API names only some.
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MenuContext(pub u32);

impl MenuContext {
    /// The main menu.
    pub const MAIN: Self = Self(0);
    /// The context BOUNCE opens its menu in, `menu_node_bounce`.
    pub const BOUNCE: Self = Self(1);
    /// The context first boot shows its Battery Type choice in.
    pub const FIRST_BOOT: Self = Self(3);
    /// The context the new-card prompt opens SD Card in, its cursor on
    /// `MENU_NEW_CARD_SELECTED`, Quick Test. Traced in QEMU.
    pub const NEW_CARD: Self = Self(4);
}

pub const MENU_NEW_CARD_SELECTED: u16 = 1;

firmware_variables! {
    pub mut menu_controller_state: MenuController, at 0x805d_b5b0;
    /// BOUNCE's menu: Quick Bounce, then Real Time Bounce.
    pub menu_node_bounce: MenuNode, at 0x8020_24cc;
    /// Context 0 nodes that patches can extend.
    pub mut menu_node_main: MenuNode, at 0x8020_256c;
    pub mut menu_node_project: MenuNode, at 0x8020_1750;
    pub mut menu_node_sound_pad: MenuNode, at 0x8020_17c8;
    pub mut menu_node_mixer: MenuNode, at 0x8020_1728;
    pub mut menu_node_system: MenuNode, at 0x8020_17f0;
}

/// Language 0 text resources: IDs 0..316 (ID 0 is "no text").
pub const GUI_TEXT_RESOURCE_COUNT: usize = 316;

impl TextId {
    /// Stock labels reused in patch menus.
    pub const LEVEL: Self = Self(39);
    pub const CANCEL: Self = Self(174);
}

/// menu-loader's language-0 heap block: header, pointers, then lengths.
pub const MENU_TEXT_MAGIC: u32 = 0x4d4c_4452;
pub const MENU_TEXT_CAPACITY: usize = GUI_TEXT_RESOURCE_COUNT + 128;
pub const MENU_TEXT_POINTERS_OFFSET: usize = 16;
pub const MENU_TEXT_LENGTHS_OFFSET: usize = MENU_TEXT_POINTERS_OFFSET + MENU_TEXT_CAPACITY * 4;

/// Look up a custom text resource registered by menu-loader, or return
/// `TextId(0)`, no text.
/// Call on the UI task after the loader has populated the menu.
#[cfg(all(target_arch = "arm", target_os = "none"))]
pub unsafe fn menu_text_id(ascii: &[u8]) -> TextId {
    use core::ptr::read_volatile as read;

    use super::gui::{gui_text_lengths_by_language, gui_text_pointers_by_language};
    unsafe {
        let pointers = gui_text_pointers_by_language.read().cast_const();
        let lengths = gui_text_lengths_by_language.read().cast_const();
        if pointers.is_null()
            || (pointers as usize).checked_add(MENU_TEXT_CAPACITY * 4) != Some(lengths as usize)
        {
            return TextId(0);
        }
        let header = pointers.cast::<u32>().sub(MENU_TEXT_POINTERS_OFFSET / 4);
        if read(header) != MENU_TEXT_MAGIC {
            return TextId(0);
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
                    return TextId(id as u32);
                }
            }
        }
        TextId(0)
    }
}
