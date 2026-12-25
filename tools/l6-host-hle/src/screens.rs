//! Stock screens the HLE draws itself, as the device shows them, through the
//! same GUI requests the firmware makes.

use crate::Error;
use crate::gui::{self, Background, Gui};
use crate::memory::Guest;
use firmware_api::l6max;

/// The recorder's transport state, which picks the home screen's icon.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Transport {
    #[default]
    Stopped,
    Recording,
    Playing,
}

/// What the recorder home screen shows.
#[derive(Clone, Debug, Default)]
pub struct Recorder {
    /// The selected project, if any.
    pub project: Option<String>,
    pub transport: Transport,
    pub elapsed_seconds: u32,
    /// Progress through the project, 0 to 100.
    pub progress_percent: u32,
    /// The battery level icon, 1 (empty) to 5 (full), or none on external
    /// power, as the emulated device runs.
    pub battery: Option<u16>,
    /// A bounce runs: the name field says so.
    pub bouncing: bool,
    /// The selected project's length, once known.
    pub length_seconds: Option<u32>,
}

/// The counter's longest time, 99:59:59.
const MAX_ELAPSED: u32 = 99 * 3600 + 59 * 60 + 59;
/// Shown in the remaining-time field while it is unknown.
const UNKNOWN_TIME: &str = "--:--:--";
/// The progress bar's full width in pixels, over 100 percent.
const PROGRESS_SCALE: f32 = 0.668;

fn units(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn clock(seconds: u32) -> String {
    let seconds = seconds.min(MAX_ELAPSED);
    format!(
        "{:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Draw and publish the recorder home screen. `card` says whether an SD card
/// is inserted.
pub fn draw_recorder_home(
    guest: &mut Guest,
    gui: &mut Gui,
    card: bool,
    recorder: &Recorder,
) -> Result<(), Error> {
    gui.clear_all(5)?;
    gui.draw_background(guest, l6max::GUI_BACKGROUND_TITLE_BAND)?;
    gui.draw_background(guest, l6max::GUI_BACKGROUND_PROJECT_ICON)?;

    let name = match &recorder.project {
        _ if recorder.bouncing => gui::text(guest, l6max::GUI_TEXT_BOUNCING)?,
        Some(project) => project.clone(),
        None if card => gui::text(guest, l6max::GUI_TEXT_NO_FILE)?,
        None => gui::text(guest, l6max::GUI_TEXT_NO_SD_CARD)?,
    };
    gui::set_widget_text(guest, l6max::GUI_WIDGET_PROJECT_NAME, &units(&name))?;
    gui.draw_widget(guest, l6max::GUI_WIDGET_PROJECT_NAME)?;

    let icon = match recorder.transport {
        Transport::Stopped => l6max::GUI_BITMAP_STOP,
        Transport::Recording => l6max::GUI_BITMAP_RECORD,
        Transport::Playing => l6max::GUI_BITMAP_PLAY,
    };
    gui::set_background_field(
        guest,
        l6max::GUI_BACKGROUND_TRANSPORT,
        Background::BITMAP,
        icon,
    )?;
    gui.draw_background(guest, l6max::GUI_BACKGROUND_TRANSPORT)?;

    let counter = clock(recorder.elapsed_seconds);
    gui::set_widget_text(guest, l6max::GUI_WIDGET_COUNTER, &units(&counter))?;
    gui.draw_widget(guest, l6max::GUI_WIDGET_COUNTER)?;
    let remaining = recorder
        .length_seconds
        .map_or(UNKNOWN_TIME.to_owned(), clock);
    gui::set_widget_text(guest, l6max::GUI_WIDGET_REMAINING, &units(&remaining))?;
    gui.draw_widget(guest, l6max::GUI_WIDGET_REMAINING)?;

    gui.draw_background(guest, l6max::GUI_BACKGROUND_PROGRESS_FRAME)?;
    let width = (recorder.progress_percent.min(100) as f32 * PROGRESS_SCALE) as u16;
    gui::set_background_field(
        guest,
        l6max::GUI_BACKGROUND_PROGRESS,
        Background::WIDTH,
        width,
    )?;
    gui.draw_background(guest, l6max::GUI_BACKGROUND_PROGRESS)?;

    if let Some(level) = recorder.battery {
        gui::set_background_field(
            guest,
            l6max::GUI_BACKGROUND_BATTERY,
            Background::BITMAP,
            level,
        )?;
        gui.draw_background(guest, l6max::GUI_BACKGROUND_BATTERY)?;
    }
    gui.publish(guest)
}
