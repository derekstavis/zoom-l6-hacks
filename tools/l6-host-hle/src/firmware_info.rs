//! The System > Firmware screen, as the device draws it on entering:
//! the banner, the SYSTEM, BOOT and CHECKSUM lines, and the Firmware
//! Update row. Observed on the device's firmware in QEMU.

use crate::Error;
use crate::gui::{self, Gui};
use crate::memory::Guest;
use firmware_api::l6max;

/// The end of the MAIN section an update package installs.
const MAIN_END: usize = 0x1f8000;

/// What the screen reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Info {
    pub system: String,
    pub boot: String,
    pub checksum: String,
}

impl Info {
    /// From MAIN NOR and the panel's flash, or the image MAIN NOR carries
    /// for it.
    pub fn read(nor: &[u8], panel: Option<&[u8]>) -> Self {
        let version = |offset: usize| {
            let digits: [u8; 4] = nor[offset..offset + 4].try_into().unwrap();
            if digits.iter().all(u8::is_ascii_digit) {
                crate::update::version_text(digits)
            } else {
                "??.??".into()
            }
        };
        let main = main_sum(nor);
        let image = panel
            .map(|flash| &flash[..crate::update::PANEL_IMAGE_BYTES])
            .unwrap_or(&nor[l6nor::nor::PANEL_IMAGE..l6nor::nor::PANEL_REGION_END]);
        let words = image.chunks_exact(4).fold(0u32, |sum, word| {
            sum.wrapping_add(u32::from_le_bytes(word.try_into().unwrap()))
        });
        Self {
            system: version(l6nor::nor::MAIN_TRAILER + 4),
            boot: version(l6nor::nor::BOOT_VERSION),
            checksum: format!("{:04X}-{:02X}", main & 0xffff, words & 0xff),
        }
    }

    pub fn enter(&self, guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
        let values = [&self.system, &self.boot, &self.checksum];
        for (line, value) in l6max::GUI_WIDGET_FIRMWARE_LINES.iter().zip(values) {
            let units: Vec<u16> = value.encode_utf16().collect();
            gui::set_widget_text(guest, line[2], &units)?;
        }
        gui.draw_background(guest, l6max::GUI_BACKGROUND_FIRMWARE_BANNER)?;
        for widget in l6max::GUI_WIDGET_FIRMWARE_LINES.iter().flatten() {
            gui.draw_widget(guest, *widget)?;
        }
        gui.draw_widget(guest, l6max::GUI_WIDGET_FIRMWARE_UPDATE_ROW)?;
        gui.draw_background(guest, l6max::GUI_BACKGROUND_FIRMWARE_UPDATE_ROW)?;
        gui.publish(guest)
    }

    pub fn leave(guest: &Guest, gui: &mut Gui) -> Result<(), Error> {
        gui.clear_background(guest, l6max::GUI_BACKGROUND_FIRMWARE_BANNER)?;
        for widget in l6max::GUI_WIDGET_FIRMWARE_LINES.iter().flatten() {
            gui.clear_widget(guest, *widget)?;
        }
        gui.clear_widget(guest, l6max::GUI_WIDGET_FIRMWARE_UPDATE_ROW)?;
        gui.clear_background(guest, l6max::GUI_BACKGROUND_FIRMWARE_UPDATE_ROW)
    }
}

/// The byte sum of the MAIN section.
fn main_sum(nor: &[u8]) -> u32 {
    nor[l6nor::nor::MAIN_IMAGE..MAIN_END]
        .iter()
        .fold(0u32, |sum, &byte| sum.wrapping_add(u32::from(byte)))
}

/// The factory session's metadata item `item`, as four bytes: in QEMU,
/// the SYSTEM and BOOT version digits for 1 and 2, the MAIN checksum's
/// four hex digits for 3.
pub fn factory_metadata(nor: &[u8], item: u8) -> Option<[u8; 4]> {
    let digits = |offset: usize| -> [u8; 4] { std::array::from_fn(|i| nor[offset + i] & 0x7f) };
    match item {
        0 => Some(l6max::FACTORY_METADATA_0),
        1 => Some(digits(l6nor::nor::MAIN_TRAILER + 4)),
        2 => Some(digits(l6nor::nor::BOOT_VERSION)),
        3 => format!("{:04X}", main_sum(nor) & 0xffff)
            .as_bytes()
            .try_into()
            .ok(),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_versions_read_as_question_marks() {
        let mut nor = vec![0xff; l6nor::nor::MAIN_NOR_SIZE];
        nor[l6nor::nor::MAIN_TRAILER + 4..l6nor::nor::MAIN_TRAILER + 8].copy_from_slice(b"0110");
        let info = Info::read(&nor, None);
        assert_eq!(
            (info.system.as_str(), info.boot.as_str()),
            ("1.10", "??.??")
        );
        assert_eq!(info.checksum.len(), 7);
    }
}
