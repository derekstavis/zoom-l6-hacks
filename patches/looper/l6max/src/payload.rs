//! L6max Looper panel prototype. Runs a simulated transport on the UI clock.
use core::ptr::{addr_of_mut, read_volatile, write_volatile};

use crate::rust::prelude::*;

#[path = "settings.rs"]
mod settings;
#[path = "view.rs"]
mod view;

menu_items! {
    MAIN => "Looper" => action(looper_open);
    TEXT => "Looper text" => info;
    TEXT => "Looper settings" => info;
    TEXT => "Record Part" => info;
    TEXT => "Setup A" => info;
    TEXT => "Setup B" => info;
    TEXT => "Setup C" => info;
    TEXT => "Setup D" => info;
    TEXT => "Clear A?" => info;
    TEXT => "Clear B?" => info;
    TEXT => "Clear C?" => info;
    TEXT => "Clear D?" => info;
    TEXT => "Clear All?" => info;
    TEXT => "Exit Looper?" => info;
    TEXT => "Source" => info;
    TEXT => "Input Port" => info;
    TEXT => "Input Channel" => info;
    TEXT => "Output Port" => info;
    TEXT => "Output Channel" => info;
    TEXT => "Part A" => info;
    TEXT => "Part B" => info;
    TEXT => "Part C" => info;
    TEXT => "Part D" => info;
    TEXT => "Clear" => info;
    TEXT => "Stay" => info;
    TEXT => "Stop & Exit" => info;
    TEXT => "CH1" => info;
    TEXT => "CH2" => info;
    TEXT => "CH3" => info;
    TEXT => "CH4" => info;
    TEXT => "CH5" => info;
    TEXT => "CH6" => info;
    TEXT => "CH7" => info;
    TEXT => "CH8" => info;
    TEXT => "MIDI" => info;
    TEXT => "Jack" => info;
    TEXT => "USB" => info;
    TEXT => "0%" => info;
    TEXT => "10%" => info;
    TEXT => "20%" => info;
    TEXT => "30%" => info;
    TEXT => "40%" => info;
    TEXT => "50%" => info;
    TEXT => "60%" => info;
    TEXT => "70%" => info;
    TEXT => "80%" => info;
    TEXT => "90%" => info;
    TEXT => "100%" => info;
    TEXT => "1" => info;
    TEXT => "2" => info;
    TEXT => "3" => info;
    TEXT => "4" => info;
    TEXT => "5" => info;
    TEXT => "6" => info;
    TEXT => "7" => info;
    TEXT => "8" => info;
    TEXT => "9" => info;
    TEXT => "10" => info;
    TEXT => "11" => info;
    TEXT => "12" => info;
    TEXT => "13" => info;
    TEXT => "14" => info;
    TEXT => "15" => info;
    TEXT => "16" => info;
}

// Menu-loader installs up to 64 items from one payload group.
const _: () = assert!(__L6_MENU_ITEMS.len() <= 64);
const PART_COUNT: usize = 4;
const PART_LABELS: [&[u8]; PART_COUNT] = [b"A", b"B", b"C", b"D"];

// Bits 1 and 2 mark the initialized window. Bit 8 enables the stock key table.
const WINDOW_ACTIVE: u32 = 0x106;
// The recorder owns this slot while its window is active and releases it
// when opening the menu. Notification and busy animation slots stay stock.
const UPDATE_SLOT: u32 = 3;
const UI_REFRESH: u32 = 0x4c4f_4f50;
const PENDING_LABEL_VISIBLE_MS: u32 = 600;
const PENDING_LABEL_PERIOD_MS: u32 = 1000;

#[repr(C)]
struct Window {
    flags: u32,
    next: u32,
    previous: u32,
    enter: extern "C" fn() -> u32,
    leave: extern "C" fn() -> u32,
    update: KeyCallback,
    keys: &'static [KeyCallback; 8],
}

type KeyCallback = extern "C" fn(u32, u32, u32) -> u32;

static KEYS: [KeyCallback; 8] = [
    ignore_key,
    key::<{ RecorderKey::Record as u8 }>,
    key::<{ RecorderKey::PlayStop as u8 }>,
    key::<{ RecorderKey::Bounce as u8 }>,
    key::<{ RecorderKey::Menu as u8 }>,
    key::<{ RecorderKey::Up as u8 }>,
    key::<{ RecorderKey::Down as u8 }>,
    key::<{ RecorderKey::Confirm as u8 }>,
];

#[unsafe(link_section = ".data.looper")]
static mut WINDOW: Window = Window {
    flags: WINDOW_ACTIVE,
    next: 0,
    previous: 0,
    enter: enter_window,
    leave: leave_window,
    update: ignore_key,
    keys: &KEYS,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Transport {
    Stopped,
    Recording,
    Playing,
    Queued,
    Overdub,
}

#[derive(Clone, Copy)]
struct Part {
    passes: u8,
    muted: bool,
    source: u8, // CH1..CH8, then MIDI.
    level: u8,
    input_usb: bool,
    output_usb: bool,
    input_channel: u8,
    output_channel: u8,
}

impl Part {
    const fn new(source: u8) -> Self {
        Self {
            passes: 0,
            muted: false,
            source,
            level: 10,
            input_usb: false,
            output_usb: false,
            input_channel: 1,
            output_channel: 1,
        }
    }
}

#[derive(Clone, Copy)]
struct Take {
    parts: [Part; PART_COUNT],
    length: u32,
}

impl Take {
    const fn new() -> Self {
        Self {
            parts: [Part::new(1), Part::new(2), Part::new(3), Part::new(4)],
            length: 0,
        }
    }
}

struct State {
    take: Take,
    previous: Take,
    undo_part: usize,
    can_undo: bool,
    redo: bool,
    pending_mute: u8,
    pending_label_started: u32,
    pending_label_visible: bool,
    target: usize,
    capture_part: usize,
    in_settings: bool,
    scene_keys: u8,
    transport: Transport,
    epoch: u32,
    last_lap: u32,
    phase: u8,
    status: &'static [u8],
}

// The window callbacks and the panel hook run on the stock UI task. The
// display callback merely queues a UI event and never reads this state.
#[unsafe(link_section = ".data.looper")]
static mut STATE: State = State {
    take: Take::new(),
    previous: Take::new(),
    undo_part: 0,
    can_undo: false,
    redo: false,
    pending_mute: 0,
    pending_label_started: 0,
    pending_label_visible: true,
    target: 0,
    capture_part: 0,
    in_settings: false,
    scene_keys: 0,
    transport: Transport::Stopped,
    epoch: 0,
    last_lap: 0,
    phase: 0,
    status: b"",
};

impl State {
    fn start(&mut self, now: u32, transport: Transport) {
        self.transport = transport;
        self.epoch = now;
        self.last_lap = 0;
        self.phase = 0;
    }

    fn stop(&mut self) {
        self.start(0, Transport::Stopped);
        self.pending_mute = 0;
        self.pending_label_visible = true;
    }

    fn commit(&mut self, length: u32) {
        self.previous = self.take;
        self.undo_part = self.capture_part;
        self.can_undo = true;
        self.redo = false;
        self.take.length = length;
        let part = &mut self.take.parts[self.capture_part];
        part.passes = part.passes.saturating_add(1);
    }

    fn tick(&mut self, now: u32) -> bool {
        let length = self.take.length;
        if length == 0 || matches!(self.transport, Transport::Stopped | Transport::Recording) {
            return false;
        }
        let elapsed = now.wrapping_sub(self.epoch);
        let lap = elapsed / length;
        let phase = ((elapsed % length) * 24 / length) as u8;
        let wrapped = lap != self.last_lap;
        if wrapped {
            self.last_lap = lap;
            for (index, part) in self.take.parts.iter_mut().enumerate() {
                if self.pending_mute & (1 << index) != 0 {
                    part.muted = !part.muted;
                }
            }
            self.pending_mute = 0;
            match self.transport {
                Transport::Queued => self.transport = Transport::Overdub,
                Transport::Overdub => {
                    self.commit(length);
                    self.transport = Transport::Playing;
                    self.status = b"";
                }
                _ => (),
            }
        }
        let label_visible = self.pending_mute == 0
            || now.wrapping_sub(self.pending_label_started) % PENDING_LABEL_PERIOD_MS
                < PENDING_LABEL_VISIBLE_MS;
        let changed = self.phase != phase || wrapped || self.pending_label_visible != label_visible;
        self.phase = phase;
        self.pending_label_visible = label_visible;
        changed
    }

    fn record(&mut self, now: u32) {
        match self.transport {
            Transport::Stopped => {
                self.capture_part = self.target;
                let transport = if self.take.length == 0 {
                    Transport::Recording
                } else {
                    Transport::Overdub
                };
                self.start(now, transport);
            }
            Transport::Recording => {
                self.commit(now.wrapping_sub(self.epoch).clamp(250, 60_000));
                self.start(now, Transport::Playing);
            }
            Transport::Playing => {
                self.capture_part = self.target;
                self.transport = Transport::Queued;
            }
            Transport::Queued => self.transport = Transport::Playing,
            Transport::Overdub => {
                self.commit(self.take.length);
                self.transport = Transport::Playing;
            }
        }
    }

    fn play_stop(&mut self, now: u32) {
        if self.transport == Transport::Recording {
            self.commit(now.wrapping_sub(self.epoch).clamp(250, 60_000));
            self.stop();
        } else if self.transport == Transport::Stopped && self.take.length != 0 {
            self.start(now, Transport::Playing);
        } else {
            self.stop();
        }
    }

    fn mute(&mut self, index: usize, now: u32) {
        let part = &mut self.take.parts[index];
        if part.passes != 0 {
            if self.transport == Transport::Stopped {
                part.muted = !part.muted;
            } else {
                let bit = 1 << index;
                self.pending_mute ^= bit;
                if self.pending_mute & bit != 0 {
                    self.pending_label_started = now;
                    self.pending_label_visible = true;
                }
            }
        }
    }

    fn undo(&mut self) {
        if self.can_undo && matches!(self.transport, Transport::Playing | Transport::Stopped) {
            let part = self.undo_part;
            self.pending_mute &= !(1 << part);
            core::mem::swap(
                &mut self.take.parts[part].passes,
                &mut self.previous.parts[part].passes,
            );
            core::mem::swap(&mut self.take.length, &mut self.previous.length);
            if self.take.length == 0 {
                self.stop();
            }
            self.redo = !self.redo;
            const UNDO: [&[u8]; PART_COUNT] = [b"Undo A", b"Undo B", b"Undo C", b"Undo D"];
            const REDO: [&[u8]; PART_COUNT] = [b"Redo A", b"Redo B", b"Redo C", b"Redo D"];
            self.status = if self.redo { UNDO[part] } else { REDO[part] };
        }
    }

    fn clear_parts(&mut self, mask: u8) {
        for (index, part) in self.take.parts.iter_mut().enumerate() {
            if mask & (1 << index) != 0 {
                part.passes = 0;
                part.muted = false;
            }
        }
        if self.take.parts.iter().all(|part| part.passes == 0) {
            self.take.length = 0;
        }
        self.can_undo = false;
        self.redo = false;
    }
}

fn window() -> u32 {
    addr_of_mut!(WINDOW) as u32
}

extern "C" fn ignore_key(_: u32, _: u32, _: u32) -> u32 {
    0
}

extern "C" fn key<const KEY: u8>(edge: u32, _: u32, _: u32) -> u32 {
    if edge != 1 {
        return 0;
    }
    unsafe {
        let state = &mut *addr_of_mut!(STATE);
        state.status = b"";
        let now = xTickCount.read();
        state.tick(now);
        match KEY {
            key if key == RecorderKey::Record as u8 => state.record(now),
            key if key == RecorderKey::PlayStop as u8 => state.play_stop(now),
            key if key == RecorderKey::Menu as u8 => {
                if matches!(state.transport, Transport::Stopped | Transport::Playing) {
                    settings::open();
                    return 0;
                }
                state.status = b"Pass in progress";
            }
            key if key == RecorderKey::Up as u8 => {
                state.target = (state.target + PART_COUNT - 1) % PART_COUNT;
            }
            key if key == RecorderKey::Down as u8 => {
                state.target = (state.target + 1) % PART_COUNT;
            }
            key if key == RecorderKey::Confirm as u8 => state.undo(),
            key if key == RecorderKey::Bounce as u8 => state.status = b"Bounce unavailable",
            _ => (),
        }
        paint(state);
    }
    0
}

unsafe fn paint(state: &State) {
    unsafe {
        l6max_record_lamp_set(u32::from(matches!(
            state.transport,
            Transport::Recording | Transport::Overdub
        )));
        l6max_play_lamp_set(u32::from(matches!(
            state.transport,
            Transport::Playing | Transport::Queued | Transport::Overdub
        )));
        view::draw(state);
    }
}

extern "C" fn enter_window() -> u32 {
    unsafe {
        // A stock push clears the previous window's live bit. Rearm our
        // descriptor on every entry so its key table works after reopening.
        write_volatile(addr_of_mut!(WINDOW.flags), WINDOW_ACTIVE);
        if (*addr_of_mut!(STATE)).in_settings {
            settings::restore();
        } else {
            gui_periodic_callback_register(UPDATE_SLOT, refresh as *const () as u32, 100);
        }
        let state = &mut *addr_of_mut!(STATE);
        state.status = b"";
        paint(state);
    }
    0
}

extern "C" fn leave_window() -> u32 {
    unsafe {
        if !(*addr_of_mut!(STATE)).in_settings {
            stop_session();
        }
        view::clear();
        gui_publish(0);
    }
    0
}

unsafe fn stop_session() {
    unsafe {
        gui_periodic_callback_unregister(UPDATE_SLOT);
        (*addr_of_mut!(STATE)).stop();
        l6max_record_lamp_set(0);
        l6max_play_lamp_set(0);
    }
}

extern "C" fn refresh() {
    unsafe {
        // Keep the compositor and the view state on the UI task.
        panel_ui_event_queue_send(0, 1, UI_REFRESH, 0, 0);
    }
}

#[unsafe(no_mangle)]
unsafe extern "C" fn looper_open() -> u32 {
    unsafe {
        if rec_mode.read() != 0
            || rec_command_running.read() != 0
            || recording_pad.read() >= 0
            || sd_card_reader_mode.read() != 0
        {
            // Use the stock recorder-busy notification.
            gui_notification_show(13);
        } else {
            gui_push_window(window());
        }
    }
    0
}

unsafe fn scene_shortcut(index: usize, edge: u32, performance: bool, settings_open: bool) -> bool {
    unsafe {
        let state = &mut *addr_of_mut!(STATE);
        let bit = 1 << index;
        if edge != 0 {
            let owned = state.scene_keys & bit != 0;
            if edge == 1 {
                state.scene_keys &= !bit;
            }
            return owned;
        }

        // The press owns its release and hold events, even if MENU or
        // an exit changes the current window while the button is held.
        state.scene_keys &= !bit;
        if !performance && !settings_open {
            return false;
        }
        state.scene_keys |= bit;
        if performance && notification_active.read() == 0 && notification_busy.read() == 0 {
            let now = xTickCount.read();
            state.tick(now);
            state.mute(index, now);
            state.status = b"";
            paint(state);
        }
        true
    }
}

#[function_entry_hook(panel_handle_main_button_event)]
unsafe extern "C" fn looper_panel_event(event: *const u32, context: *mut u32) {
    unsafe {
        // Recorder controls normally go through the native key table.
        // Scene keys, the timer event and settings-root shortcuts reach here.
        if *event == 0 {
            let key = *event.add(2);
            let is_settings = (*addr_of_mut!(STATE)).in_settings;
            let current = current_window.read();
            let performance = current == window();
            let settings_open = is_settings && current == GUI_MAIN_MENU_WINDOW;
            if (UI_EVENT_SCENE_A..UI_EVENT_SCENE_A + PART_COUNT as u32).contains(&key)
                && scene_shortcut(
                    (key - UI_EVENT_SCENE_A) as usize,
                    *event.add(1),
                    performance,
                    settings_open,
                )
            {
                return hook_done();
            }
            if key == UI_REFRESH {
                let state = &mut *addr_of_mut!(STATE);
                if performance {
                    if state.tick(xTickCount.read()) {
                        paint(state);
                    }
                } else if is_settings && current == GUI_MAIN_MENU_WINDOW {
                    state.tick(xTickCount.read());
                } else if is_settings {
                    settings::restore();
                    stop_session();
                }
                return hook_done();
            }
            if settings_open && key == UI_EVENT_MENU {
                let depth = (MENU_CONTROLLER as *const u8).add(MENU_CONTROLLER_DEPTHS);
                if *event.add(1) == 0
                    && read_volatile(depth) == 0
                    && notification_active.read() == 0
                    && notification_busy.read() == 0
                {
                    // The native root's stock destination is the recorder.
                    // Nested Back uses the original controller unchanged.
                    gui_push_window(window());
                    return hook_done();
                }
            }
            if settings_open && key == UI_EVENT_PLAY_STOP {
                if *event.add(1) == 0 {
                    (*addr_of_mut!(STATE)).stop();
                    gui_push_window(window());
                }
                return hook_done();
            }
        }
        hook_continue(event, context)
    }
}
