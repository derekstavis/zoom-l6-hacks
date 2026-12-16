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
}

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
#[cfg(all(target_arch = "arm", target_os = "none"))]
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
