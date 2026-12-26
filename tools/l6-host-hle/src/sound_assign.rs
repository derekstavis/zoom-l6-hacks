//! The Sound Assign file chooser, as the device shows it: "None Assigned",
//! then the pad folder's WAVs, under the menu's title band, highlight and
//! scroll bar. Observed on the device's firmware in QEMU through its GUI
//! calls: entering draws the band, the title, the highlight, an empty
//! scroll bar and the rows; a move redraws the highlight and the rows;
//! leaving clears the band, the highlight and the scroll bar.

use crate::Error;
use crate::gui::{self, Gui, Widget};
use crate::memory::Guest;
use firmware_api::l6max;

/// Background descriptor field offsets.
const BACKGROUND_Y: u32 = 6;
const BACKGROUND_HEIGHT: u32 = 10;
/// The first row's top, as the menu's.
const TOP: u16 = 16;

/// One pad's chooser.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chooser {
    /// The pad, 0-3.
    pub pad: usize,
    /// The WAVs in the pad's folder, by name.
    pub files: Vec<String>,
    /// The highlighted row: 0 is none, then each file.
    pub cursor: usize,
}

impl Chooser {
    pub fn new(pad: usize, files: Vec<String>) -> Result<Self, Error> {
        if files.len() + 1 > l6max::GUI_WIDGET_SOUND_ASSIGN_ROWS.len() {
            // A longer list scrolls; how it draws has not been observed.
            return Err(Error::Unsupported {
                service: format!("a Sound Assign list of {} files", files.len()),
                payload: "the GUI".into(),
            });
        }
        Ok(Self {
            pad,
            files,
            cursor: 0,
        })
    }

    fn rows(&self) -> usize {
        self.files.len() + 1
    }

    pub fn down(&mut self) {
        self.cursor = (self.cursor + 1) % self.rows();
    }

    pub fn up(&mut self) {
        self.cursor = (self.cursor + self.rows() - 1) % self.rows();
    }

    /// The highlighted file, or none.
    pub fn chosen(&self) -> Option<&str> {
        self.cursor
            .checked_sub(1)
            .map(|index| self.files[index].as_str())
    }

    /// Draw the chooser as it enters.
    pub fn enter(&self, guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
        for (row, widget) in l6max::GUI_WIDGET_SOUND_ASSIGN_ROWS.into_iter().enumerate() {
            let text = match row {
                0 => l6max::SOUND_ASSIGN_NONE,
                _ => self.files.get(row - 1).map_or("", String::as_str),
            };
            let units: Vec<u16> = text.encode_utf16().collect();
            gui::set_widget_text(guest, widget, &units)?;
        }
        let title = l6max::GUI_WIDGET_MENU_TITLE;
        gui::set_widget_field(guest, title, Widget::RESOURCE, l6max::GUI_TEXT_SOUND_ASSIGN)?;
        gui.draw_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
        gui.draw_widget(guest, title)?;
        let bar = l6max::GUI_BACKGROUND_MENU_SCROLL_BAR;
        gui::set_background_field(guest, bar, BACKGROUND_Y, TOP)?;
        gui::set_background_field(guest, bar, BACKGROUND_HEIGHT, 0)?;
        self.draw(guest, gui)
    }

    /// Draw the highlight and the rows, and publish.
    pub fn draw(&self, guest: &mut Guest, gui: &mut Gui) -> Result<(), Error> {
        let highlight = l6max::GUI_BACKGROUND_MENU_HIGHLIGHT;
        gui.clear_background(guest, highlight)?;
        let y = TOP + self.cursor as u16 * l6max::MENU_ROW_PITCH;
        gui::set_background_field(guest, highlight, BACKGROUND_Y, y)?;
        gui.draw_background(guest, highlight)?;
        gui.draw_background(guest, l6max::GUI_BACKGROUND_MENU_SCROLL_BAR)?;
        for (row, widget) in l6max::GUI_WIDGET_SOUND_ASSIGN_ROWS.into_iter().enumerate() {
            if row >= self.rows() {
                continue;
            }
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
        gui.publish(guest)
    }

    /// Clear what the chooser drew, as it leaves.
    pub fn leave(guest: &Guest, gui: &mut Gui) -> Result<(), Error> {
        gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_TITLE_BAND)?;
        gui.clear_widget(guest, l6max::GUI_WIDGET_MENU_TITLE)?;
        for widget in l6max::GUI_WIDGET_SOUND_ASSIGN_ROWS {
            gui.clear_widget(guest, widget)?;
        }
        gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_HIGHLIGHT)?;
        gui.clear_background(guest, l6max::GUI_BACKGROUND_MENU_SCROLL_BAR)
    }
}

/// The pad's folder on the card.
pub fn folder(pad: usize) -> String {
    format!("SOUND_PAD\\PAD{}", pad + 1)
}

/// What the firmware keeps in an unassigned pad's path.
const NO_ASSIGN: &str = "NO ASSIGN";

/// Pad `pad`'s assigned file in the active settings, as a path below
/// `A:\\` with `\\` separators.
pub fn assigned(guest: &Guest, pad: usize) -> Result<Option<String>, Error> {
    let address = l6max::sound_pad_paths + pad as u32 * l6max::SOUND_PAD_PATH_BYTES;
    let mut units = Vec::new();
    for index in 0..l6max::SOUND_PAD_PATH_BYTES / 2 {
        match guest.u16(address + index * 2)? {
            0 => break,
            unit => units.push(unit),
        }
    }
    let path = String::from_utf16_lossy(&units);
    Ok(path.strip_prefix("A:\\").map(str::to_owned))
}

/// Point pad `pad` at `path` (below `A:\\`, `\\`-separated) in the active
/// settings, or at nothing.
pub fn assign(guest: &mut Guest, pad: usize, path: Option<&str>) -> Result<(), Error> {
    let text = path.map_or_else(|| NO_ASSIGN.to_owned(), |path| format!("A:\\{path}"));
    let mut bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    bytes.resize(l6max::SOUND_PAD_PATH_BYTES as usize, 0);
    let address = l6max::sound_pad_paths + pad as u32 * l6max::SOUND_PAD_PATH_BYTES;
    guest.write(address, &bytes)
}
