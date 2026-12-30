// Values received through Mixer Control via MIDI. Included at the payload
// root so its menu items and preference are recorded for the builder.

use crate::rust::config::Config;

config_keys! {
    namespace "knob-dialog";
    MIDI_VALUES: bool = { id: 1, schema: 1, default: true };
}

menu_items! {
    SYSTEM => "MIDI Knob Values" => submenu;
    SUBMENU => "Show" => action(show_midi_values);
    SUBMENU => "Hide" => action(hide_midi_values);
}

const MIDI_UNREAD: u8 = 0;
const MIDI_SHOWN: u8 = 1;
const MIDI_HIDDEN: u8 = 2;
const NOTICE_DONE: u32 = 0x0f;
const NOTICE_ERROR: u32 = 0x14;

// The preference is read once and cached: a controller can send a stream of
// Control Changes, and each one passes through the hook below. The menu
// actions and the hook both run on the UI task.
#[unsafe(link_section = ".data.knob_dialog_midi")]
static MIDI_MODE: AtomicU8 = AtomicU8::new(MIDI_UNREAD);

fn midi_values_shown() -> bool {
    let mode = MIDI_MODE.load(Ordering::Relaxed);
    if mode != MIDI_UNREAD {
        return mode == MIDI_SHOWN;
    }
    let shown = unsafe { Config::connect() }
        .and_then(|config| MIDI_VALUES.read(&config))
        .unwrap_or(true);
    MIDI_MODE.store(
        if shown { MIDI_SHOWN } else { MIDI_HIDDEN },
        Ordering::Relaxed,
    );
    shown
}

unsafe fn save_midi_values(shown: bool) -> u32 {
    MIDI_MODE.store(
        if shown { MIDI_SHOWN } else { MIDI_HIDDEN },
        Ordering::Relaxed,
    );
    let saved = unsafe { Config::connect() }.and_then(|config| {
        MIDI_VALUES
            .stage(&config, shown)
            .and_then(|()| config.request_save())
    });
    unsafe {
        gui_notification_show(if saved.is_ok() {
            NOTICE_DONE
        } else {
            NOTICE_ERROR
        })
    };
    0
}

unsafe extern "C" fn show_midi_values() -> u32 {
    unsafe { save_midi_values(true) }
}

unsafe extern "C" fn hide_midi_values() -> u32 {
    unsafe { save_midi_values(false) }
}

/// Maps a Mixer Control via MIDI parameter to the dialog's channel and mode.
/// The firmware numbers parameters in groups of eight channels: High, Freq,
/// Mid, Low, Sub-Mix, Aux1, Aux2, Efx, Pan, Level, then Mute and globals.
fn midi_parameter_mode(parameter: u32) -> Option<(u32, u32)> {
    let mode = match parameter >> 3 {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 7,
        5 => 4,
        6 => 5,
        7 => 6,
        8 => 8,
        9 => 9,
        _ => return None,
    };
    Some((parameter & 7, mode))
}

/// The UI task applies a received mixer Control Change through this routine.
/// Its only direct caller is the UI event dispatcher, which reaches it with a
/// tail call, so an entry hook sees every MIDI parameter change and nothing
/// from the panel. It runs on the same task as `knob_changed`.
#[function_entry_hook(mixer_apply_midi_parameter)]
pub unsafe fn midi_parameter_received(parameter: u32, value: u32) {
    let applied = hook_continue(parameter, value);
    if let Some((channel, mode)) = midi_parameter_mode(parameter)
        && midi_values_shown()
    {
        unsafe { queue_knob_event(channel, mode) };
    }
    applied
}
