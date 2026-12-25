//! Firmware updates as the L6max application handles them, observed on its
//! firmware in QEMU:
//!
//! - At startup a valid `L6max.BIN` of another version than the running one
//!   is offered in the Firmware Update dialog (system mode 6). An invalid
//!   one is rejected (mode 1) and startup goes on. A valid one of the same
//!   version starts up as without it.
//! - Execute shows "Please restart."; the update marker reaches MAIN NOR
//!   as the device powers off, for the installer at the next start.
//! - The first start after an installation finds the marker (mode 4) and
//!   clears it.
//! - Every start programs the panel when its flash does not hold the
//!   version MAIN NOR carries for it, a blank panel included.

use crate::Error;
use crate::gui::{self, Gui, Widget};
use crate::memory::Guest;
use firmware_api::l6max;

pub const PACKAGE_FILE: &str = "L6max.BIN";
/// The package's MAIN version: its MAIN trailer's second word.
const PACKAGE_VERSION: usize = 0x1a31fc;
/// `system_mode` values.
pub const MODE_REJECTED: u32 = 1;
pub const MODE_INSTALLED: u32 = 4;
pub const MODE_OFFERED: u32 = 6;
/// The progress window's first word: bit 8 marks preparation done.
const PREPARED: u32 = 0x100;
/// The menu's first row top and row pitch.
const TOP: u16 = 16;
const BACKGROUND_Y: u32 = 6;

/// What startup makes of a package on the card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Package {
    Rejected,
    /// Valid, with this four-digit MAIN version.
    Valid([u8; 4]),
}

pub fn package(bytes: &[u8]) -> Package {
    match l6fw::update::validate(bytes) {
        Ok(_) => Package::Valid(
            bytes[PACKAGE_VERSION..PACKAGE_VERSION + 4]
                .try_into()
                .unwrap(),
        ),
        Err(_) => Package::Rejected,
    }
}

/// "0115" as the dialog shows it, "1.15".
pub fn version_text(version: [u8; 4]) -> String {
    let text = String::from_utf8_lossy(&version).into_owned();
    let major = text[..2].trim_start_matches('0');
    format!(
        "{}.{}",
        if major.is_empty() { "0" } else { major },
        &text[2..]
    )
}

/// The Firmware Update dialog.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dialog {
    pub installed: [u8; 4],
    pub offered: [u8; 4],
    /// 0 Execute, 1 Cancel, where it opens.
    pub cursor: usize,
}

impl Dialog {
    pub fn new(installed: [u8; 4], offered: [u8; 4]) -> Self {
        Self {
            installed,
            offered,
            cursor: 1,
        }
    }

    /// Up and down both move to the other row.
    pub fn toggle(&mut self) {
        self.cursor ^= 1;
    }

    pub fn enter(&self, guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
        let title = l6max::GUI_WIDGET_MENU_TITLE;
        gui.draw_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
        gui::set_widget_field(
            guest,
            title,
            Widget::RESOURCE,
            l6max::GUI_TEXT_FIRMWARE_UPDATE,
        )?;
        gui.draw_widget(guest, title)?;
        let [execute, cancel, _] = l6max::GUI_WIDGET_MENU_ROWS;
        gui::set_widget_field(
            guest,
            execute,
            Widget::RESOURCE,
            l6max::GUI_TEXT_UPDATE_EXECUTE,
        )?;
        gui::set_widget_field(guest, cancel, Widget::RESOURCE, l6max::MENU_TEXT_CANCEL)?;
        self.draw_rows(guest, gui)?;
        let text = format!(
            "{} -> {}",
            version_text(self.installed),
            version_text(self.offered)
        );
        let units: Vec<u16> = text.encode_utf16().collect();
        let versions = l6max::GUI_WIDGET_UPDATE_VERSIONS;
        gui::set_widget_text(guest, versions, &units)?;
        gui.draw_widget(guest, versions)?;
        gui.publish(guest)
    }

    /// Draw the highlight and both rows, and publish.
    pub fn draw(&self, guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
        self.draw_rows(guest, gui)?;
        gui.publish(guest)
    }

    fn draw_rows(&self, guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
        let highlight = l6max::GUI_BACKGROUND_MENU_HIGHLIGHT;
        gui.clear_background(guest, highlight)?;
        let y = TOP + self.cursor as u16 * l6max::MENU_ROW_PITCH;
        gui::set_background_field(guest, highlight, BACKGROUND_Y, y)?;
        gui.draw_background(guest, highlight)?;
        for (row, widget) in l6max::GUI_WIDGET_MENU_ROWS[..2].iter().copied().enumerate() {
            gui::set_widget_field(
                guest,
                widget,
                Widget::POLARITY,
                u16::from(row == self.cursor),
            )?;
            gui::set_widget_field(guest, widget, Widget::X, 3)?;
            gui::set_widget_field(guest, widget, Widget::WIDTH, 116)?;
            gui.draw_widget(guest, widget)?;
        }
        Ok(())
    }

    pub fn leave(guest: &Guest, gui: &mut Gui) -> Result<(), Error> {
        gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
        gui.clear_widget(guest, l6max::GUI_WIDGET_MENU_TITLE)?;
        for widget in &l6max::GUI_WIDGET_MENU_ROWS[..2] {
            gui.clear_widget(guest, *widget)?;
        }
        gui.clear_widget(guest, l6max::GUI_WIDGET_UPDATE_VERSIONS)?;
        gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_HIGHLIGHT)
    }
}

/// The screen Execute leads to; the update is ready once it shows.
pub fn enter_progress(guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
    let title = l6max::GUI_WIDGET_MENU_TITLE;
    gui.draw_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
    gui::set_widget_field(
        guest,
        title,
        Widget::RESOURCE,
        l6max::GUI_TEXT_FIRMWARE_UPDATE,
    )?;
    gui.draw_widget(guest, title)?;
    gui.draw_background(guest, l6max::GUI_BACKGROUND_UPDATE_PICTURE)?;
    gui.draw_widget(guest, l6max::GUI_WIDGET_UPDATE_RESTART)?;
    let window = l6max::GUI_UPDATE_PROGRESS_WINDOW;
    let flags = guest.u32(window)?;
    guest.set_u32(window, flags | PREPARED)?;
    gui.publish(guest)
}

/// Bytes of panel flash the application programs.
pub const PANEL_IMAGE_BYTES: usize = 0x4000;
const PANEL_FLASH_BYTES: usize = 0x10000;
const PANEL_FLASH_BASE: u32 = 0x0800_0000;
const PANEL_PAGE: usize = 0x100;
/// The image's version: its trailer's second word.
const PANEL_VERSION: usize = PANEL_IMAGE_BYTES - 4;

/// Program `flash` (none when blank) with `image`, unless it already holds
/// `image`'s version; the new flash and the trace lines QEMU's panel logs.
pub fn program_panel(flash: Option<&[u8]>, image: &[u8]) -> Option<(Vec<u8>, Vec<String>)> {
    let version = &image[PANEL_VERSION..PANEL_IMAGE_BYTES];
    if !version.iter().all(u8::is_ascii_digit)
        || flash.and_then(|flash| flash.get(PANEL_VERSION..PANEL_IMAGE_BYTES)) == Some(version)
    {
        return None;
    }
    let mut programmed = flash.map_or_else(|| vec![0xff; PANEL_FLASH_BYTES], <[u8]>::to_vec);
    programmed[..PANEL_IMAGE_BYTES].copy_from_slice(image);
    let mut trace = vec![format!(
        "l6 panel ROM erase {} pages\n",
        PANEL_IMAGE_BYTES / 0x400
    )];
    for (index, page) in image.chunks(PANEL_PAGE).enumerate() {
        trace.push(format!(
            "l6 panel ROM write {:08x} {} bytes: {:02x} {:02x} {:02x} {:02x}\n",
            PANEL_FLASH_BASE + (index * PANEL_PAGE) as u32,
            page.len(),
            page[0],
            page[1],
            page[2],
            page[3]
        ));
    }
    trace.push("l6 panel ROM 16 KiB image match: yes\n".into());
    Some((programmed, trace))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_read_as_the_dialog_shows_them() {
        assert_eq!(version_text(*b"0110"), "1.10");
        assert_eq!(version_text(*b"0115"), "1.15");
    }

    #[test]
    fn the_panel_is_programmed_once_per_version() {
        let mut image = vec![0x5a; PANEL_IMAGE_BYTES];
        image[PANEL_VERSION..].copy_from_slice(b"0101");
        let (flash, trace) = program_panel(None, &image).unwrap();
        assert_eq!(flash.len(), PANEL_FLASH_BYTES);
        assert_eq!(
            trace
                .iter()
                .filter(|line| line.starts_with("l6 panel ROM write 080"))
                .count(),
            64
        );
        assert!(program_panel(Some(&flash), &image).is_none());
        image[PANEL_VERSION..].copy_from_slice(b"0102");
        assert!(program_panel(Some(&flash), &image).is_some());
    }
}
