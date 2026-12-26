//! L6max Looper panel prototype. Runs a simulated transport on the UI clock.
use core::ptr::{addr_of_mut, read_volatile, write_volatile};

use crate::rust::prelude::*;

#[cfg(patch_feature = "sd-playback")]
#[path = "audio.rs"]
mod audio;

#[cfg(patch_feature = "sd-playback")]
#[path = "workspace.rs"]
mod workspace;

#[cfg(patch_feature = "sd-playback")]
#[path = "wave.rs"]
mod wave;

#[cfg(patch_feature = "sd-playback")]
#[path = "smf.rs"]
mod smf;

#[cfg(patch_feature = "sd-playback")]
#[path = "midi.rs"]
mod midi;

#[cfg(patch_feature = "sd-playback")]
#[path = "project.rs"]
mod project;

#[cfg(patch_feature = "sd-playback")]
#[path = "project_menu.rs"]
mod project_menu;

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
const MIDI_SOURCE: u8 = 9;
const PART_COUNT: usize = 4;
const PART_LABELS: [&[u8]; PART_COUNT] = [b"A", b"B", b"C", b"D"];

// Bits 1 and 2 mark the initialized window. Bit 8 enables the stock key table.
const WINDOW_ACTIVE: u32 = 0x106;
// The recorder owns this slot while its window is active and releases it
// when opening the menu. Notification and busy animation slots stay stock.
const UPDATE_SLOT: u32 = 3;
#[cfg(patch_feature = "sd-playback")]
const UI_EVENT_SD_CARD: u32 = 0x45;
const UI_REFRESH: u32 = 0x4c4f_4f50;
const MENU_HOLD_MS: u32 = 600;
const STATUS_MS: u32 = 1000;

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
    menu_key,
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum Status {
    None,
    Undo,
    Redo,
    PassInProgress,
    BounceUnavailable,
    #[cfg(patch_feature = "sd-playback")]
    LoadingClip,
    #[cfg(patch_feature = "sd-playback")]
    ClipUnavailable,
    #[cfg(patch_feature = "sd-playback")]
    CaptureUnavailable,
    #[cfg(patch_feature = "sd-playback")]
    PreparingCapture,
    #[cfg(patch_feature = "sd-playback")]
    SavingTake,
    #[cfg(patch_feature = "sd-playback")]
    TakeSaved,
    #[cfg(patch_feature = "sd-playback")]
    SaveFailed,
    #[cfg(patch_feature = "sd-playback")]
    MidiFull,
    #[cfg(patch_feature = "sd-playback")]
    ProjectUnavailable,
    #[cfg(patch_feature = "sd-playback")]
    OpeningProject,
    #[cfg(patch_feature = "sd-playback")]
    ProjectSelected,
    #[cfg(patch_feature = "sd-playback")]
    NewProject,
    #[cfg(patch_feature = "sd-playback")]
    NoProjects,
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
    #[cfg(patch_feature = "sd-playback")]
    project: Option<project::Folder>,
    #[cfg(patch_feature = "sd-playback")]
    project_dirty: bool,
    #[cfg(patch_feature = "sd-playback")]
    project_generation: Option<u32>,
    #[cfg(patch_feature = "sd-playback")]
    save_on_stop: bool,
    take: Take,
    previous: Take,
    undo_part: usize,
    can_undo: bool,
    redo: bool,
    pending_mute: u8,
    target: usize,
    capture_part: usize,
    in_settings: bool,
    menu_pressed_at: Option<u32>,
    scene_keys: u8,
    transport: Transport,
    epoch: u32,
    last_lap: u32,
    phase: u8,
    elapsed_seconds: u32,
    status: Status,
    status_since: u32,
}

// The window callbacks and the panel hook run on the stock UI task. The
// display callback merely queues a UI event and never reads this state.
#[unsafe(link_section = ".data.looper")]
static mut STATE: State = State {
    #[cfg(patch_feature = "sd-playback")]
    project: Some(project::Folder::DEMO),
    #[cfg(patch_feature = "sd-playback")]
    project_dirty: false,
    #[cfg(patch_feature = "sd-playback")]
    project_generation: None,
    #[cfg(patch_feature = "sd-playback")]
    save_on_stop: false,
    take: Take::new(),
    previous: Take::new(),
    undo_part: 0,
    can_undo: false,
    redo: false,
    pending_mute: 0,
    target: 0,
    capture_part: 0,
    in_settings: false,
    menu_pressed_at: None,
    scene_keys: 0,
    transport: Transport::Stopped,
    epoch: 0,
    last_lap: 0,
    phase: 0,
    elapsed_seconds: 0,
    status: Status::None,
    status_since: 0,
};

impl State {
    fn start(&mut self, now: u32, transport: Transport) {
        self.transport = transport;
        self.epoch = now;
        self.last_lap = 0;
        self.phase = 0;
        self.elapsed_seconds = 0;
    }

    fn stop(&mut self) {
        #[cfg(patch_feature = "sd-playback")]
        audio::stop();
        self.start(0, Transport::Stopped);
        self.pending_mute = 0;
    }

    fn can_open_menu(&self) -> bool {
        #[cfg(patch_feature = "sd-playback")]
        if audio::project_busy()
            || matches!(
                self.status,
                Status::LoadingClip | Status::PreparingCapture | Status::SavingTake
            )
        {
            return false;
        }
        matches!(self.transport, Transport::Stopped | Transport::Playing)
    }

    fn show_status(&mut self, status: Status, now: u32) {
        self.status = status;
        self.status_since = now;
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

    #[cfg(patch_feature = "sd-playback")]
    fn tick(&mut self, now: u32) -> bool {
        let changed = audio::update(self, now);
        let expired = !matches!(
            self.status,
            Status::None | Status::LoadingClip | Status::PreparingCapture | Status::SavingTake
        ) && now.wrapping_sub(self.status_since) >= STATUS_MS;
        if expired {
            self.status = Status::None;
        }
        changed || expired
    }

    #[cfg(not(patch_feature = "sd-playback"))]
    fn tick(&mut self, now: u32) -> bool {
        let status_expired =
            self.status != Status::None && now.wrapping_sub(self.status_since) >= STATUS_MS;
        if status_expired {
            self.status = Status::None;
        }
        let length = self.take.length;
        if self.transport == Transport::Stopped {
            return status_expired;
        }
        let elapsed = now.wrapping_sub(self.epoch);
        let position = if length == 0 {
            elapsed
        } else {
            elapsed % length
        };
        let seconds = (position / 1000).min(99 * 60 + 59);
        let clock_changed = self.elapsed_seconds != seconds;
        self.elapsed_seconds = seconds;
        if length == 0 {
            return status_expired || clock_changed;
        }
        let lap = elapsed / length;
        let phase = (position * 24 / length) as u8;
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
                    self.status = Status::None;
                }
                _ => (),
            }
        }
        let changed = self.phase != phase || wrapped || status_expired || clock_changed;
        self.phase = phase;
        changed
    }

    #[cfg(not(patch_feature = "sd-playback"))]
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

    #[cfg(not(patch_feature = "sd-playback"))]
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

    #[cfg(not(patch_feature = "sd-playback"))]
    fn mute(&mut self, index: usize) {
        let part = &mut self.take.parts[index];
        if part.passes != 0 {
            if self.transport == Transport::Stopped {
                part.muted = !part.muted;
            } else {
                self.pending_mute ^= 1 << index;
            }
        }
    }

    fn undo(&mut self, now: u32) {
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
            self.show_status(
                if self.redo {
                    Status::Undo
                } else {
                    Status::Redo
                },
                now,
            );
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
    #[cfg(patch_feature = "sd-playback")]
    if audio::project_busy() {
        return 0;
    }
    unsafe {
        let state = &mut *addr_of_mut!(STATE);
        state.status = Status::None;
        let now = xTickCount.read();
        state.tick(now);
        match KEY {
            #[cfg(not(patch_feature = "sd-playback"))]
            key if key == RecorderKey::Record as u8 => state.record(now),
            #[cfg(not(patch_feature = "sd-playback"))]
            key if key == RecorderKey::PlayStop as u8 => state.play_stop(now),
            #[cfg(patch_feature = "sd-playback")]
            key if key == RecorderKey::PlayStop as u8 => audio::play_stop(state, now),
            #[cfg(patch_feature = "sd-playback")]
            key if key == RecorderKey::Record as u8 => audio::record(state, now),
            key if key == RecorderKey::Up as u8 => {
                state.target = (state.target + PART_COUNT - 1) % PART_COUNT;
            }
            key if key == RecorderKey::Down as u8 => {
                state.target = (state.target + 1) % PART_COUNT;
            }
            #[cfg(not(patch_feature = "sd-playback"))]
            key if key == RecorderKey::Confirm as u8 => state.undo(now),
            #[cfg(patch_feature = "sd-playback")]
            key if key == RecorderKey::Confirm as u8 => audio::undo(state),
            key if key == RecorderKey::Bounce as u8 => {
                state.show_status(Status::BounceUnavailable, now);
            }
            _ => (),
        }
        paint(state);
    }
    0
}

extern "C" fn menu_key(edge: u32, _: u32, _: u32) -> u32 {
    unsafe {
        let state = &mut *addr_of_mut!(STATE);
        let now = xTickCount.read();
        state.tick(now);
        match edge {
            1 if state.can_open_menu() => state.menu_pressed_at = Some(now),
            1 => {
                state.menu_pressed_at = None;
                state.show_status(Status::PassInProgress, now);
                paint(state);
            }
            0 => {
                if let Some(pressed_at) = state.menu_pressed_at {
                    open_menu(state, now, now.wrapping_sub(pressed_at) >= MENU_HOLD_MS);
                }
            }
            _ => (),
        }
    }
    0
}

unsafe fn open_menu(state: &mut State, now: u32, setup: bool) {
    state.menu_pressed_at = None;
    if state.can_open_menu() {
        unsafe { settings::open(setup.then_some(state.target)) };
    } else {
        state.show_status(Status::PassInProgress, now);
        unsafe { paint(state) };
    }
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
            #[cfg(patch_feature = "sd-playback")]
            gui_periodic_callback_register(UPDATE_SLOT, refresh as *const () as u32, 100);
        } else {
            gui_periodic_callback_register(UPDATE_SLOT, refresh as *const () as u32, 100);
        }
        let state = &mut *addr_of_mut!(STATE);
        state.status = Status::None;
        #[cfg(patch_feature = "sd-playback")]
        if audio::project_busy() {
            state.show_status(Status::OpeningProject, xTickCount.read());
        }
        paint(state);
    }
    0
}

extern "C" fn leave_window() -> u32 {
    unsafe {
        (*addr_of_mut!(STATE)).menu_pressed_at = None;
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
            state.tick(xTickCount.read());
            #[cfg(not(patch_feature = "sd-playback"))]
            state.mute(index);
            #[cfg(patch_feature = "sd-playback")]
            audio::mute(state, index);
            state.status = Status::None;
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
            #[cfg(patch_feature = "sd-playback")]
            if key == UI_EVENT_SD_CARD {
                audio::media_changed();
                let state = &mut *addr_of_mut!(STATE);
                state.stop();
                state.project = Some(project::Folder::DEMO);
                state.project_dirty = false;
                state.project_generation = None;
                state.save_on_stop = false;
                state.take = Take::new();
                state.can_undo = false;
                state.redo = false;
                if performance {
                    paint(state);
                }
            }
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
                    let now = xTickCount.read();
                    #[cfg(patch_feature = "sd-playback")]
                    if let Some(reply) = audio::project_reply() {
                        project_menu::apply(reply, now);
                        return hook_done();
                    }
                    let changed = state.tick(now);
                    if notification_active.read() != 0 || notification_busy.read() != 0 {
                        state.menu_pressed_at = None;
                    }
                    if state
                        .menu_pressed_at
                        .is_some_and(|pressed_at| now.wrapping_sub(pressed_at) >= MENU_HOLD_MS)
                    {
                        open_menu(state, now, true);
                    } else if changed {
                        paint(state);
                    }
                } else if is_settings && current == GUI_MAIN_MENU_WINDOW {
                    let now = xTickCount.read();
                    state.tick(now);
                    #[cfg(patch_feature = "sd-playback")]
                    if let Some(reply) = audio::project_reply() {
                        project_menu::apply(reply, now);
                    }
                } else if is_settings {
                    settings::restore();
                    stop_session();
                }
                return hook_done();
            }
            #[cfg(patch_feature = "sd-playback")]
            if settings_open && audio::project_busy() && project_menu::owns_key(key) {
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
                    let state = &mut *addr_of_mut!(STATE);
                    #[cfg(patch_feature = "sd-playback")]
                    audio::stop_and_save(state);
                    #[cfg(not(patch_feature = "sd-playback"))]
                    state.stop();
                    gui_push_window(window());
                }
                return hook_done();
            }
        }
        hook_continue(event, context)
    }
}
