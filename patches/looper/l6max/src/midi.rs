//! Capture live channel messages against the Looper's frame clock.
use core::cell::UnsafeCell;
use core::ptr;
use core::sync::atomic::{
    AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

use super::audio::{self, MAX_FRAMES};
use super::project::{MIDI_EVENT_LIMIT, MidiPort};
use super::smf::{Event, Reader, Writer};
use super::*;

#[unsafe(link_section = ".data.looper")]
static BUFFER: AtomicPtr<Event> = AtomicPtr::new(ptr::null_mut());
#[unsafe(link_section = ".data.looper")]
static EVENTS: AtomicU32 = AtomicU32::new(0);
#[unsafe(link_section = ".data.looper")]
static INPUT_PORT: AtomicU32 = AtomicU32::new(0);
#[unsafe(link_section = ".data.looper")]
static OUTPUT_TASK: AtomicPtr<u8> = AtomicPtr::new(ptr::null_mut());

#[derive(Clone, Copy)]
struct Parser {
    status: u8,
    count: u8,
    bytes: [u8; 3],
}

impl Parser {
    const EMPTY: Self = Self {
        status: 0,
        count: 0,
        bytes: [0; 3],
    };

    fn feed(&mut self, byte: u8) -> Option<[u8; 3]> {
        if byte >= 0xf8 {
            return None;
        }
        if byte >= 0x80 {
            self.status = if byte < 0xf0 { byte } else { 0 };
            self.bytes = [self.status, 0, 0];
            self.count = 0;
            return None;
        }
        if self.status == 0 {
            return None;
        }
        self.count += 1;
        self.bytes[usize::from(self.count)] = byte;
        if self.count < data_bytes(self.status) {
            return None;
        }
        self.count = 0;
        Some(self.bytes)
    }
}

// The USB receive task has exclusive access while a USB pass is active.
// The worker resets it before starting the next capture.
#[unsafe(link_section = ".data.looper")]
static mut USB_PARSER: Parser = Parser::EMPTY;

fn data_bytes(status: u8) -> u8 {
    if matches!(status, 0xc0..=0xdf) { 1 } else { 2 }
}

// Reset at the start of every recording or edit, including audio, so an
// earlier overflow cannot mask an unrelated storage failure.
pub(super) fn reset_count() {
    EVENTS.store(0, Relaxed);
}

pub(super) fn failure_status() -> Status {
    if EVENTS.load(Acquire) > MIDI_EVENT_LIMIT {
        Status::MidiFull
    } else {
        Status::SaveFailed
    }
}

// Only the storage worker loads clips and saves overdubs. Keep the length
// of each loaded revision here so it need not borrow the sender's clips
// or read the file twice before merging. Empty parts skip this check.
#[unsafe(link_section = ".data.looper")]
static LOADED_EVENTS: [AtomicU32; PART_COUNT] = [const { AtomicU32::new(0) }; PART_COUNT];

pub(super) struct Capture;

impl Capture {
    pub unsafe fn new(input: MidiPort) -> Self {
        let port = u32::from(input.channel()) | (u32::from(input.usb()) << 4);
        INPUT_PORT.store(port, Relaxed);
        unsafe { (&raw mut USB_PARSER).write(Parser::EMPTY) };
        BUFFER.store(workspace::capture().cast(), Relaxed);
        Self
    }

    pub fn check_merge(&self, index: usize) -> Result<(), ()> {
        if EVENTS.load(Acquire) + LOADED_EVENTS[index].load(Relaxed) > MIDI_EVENT_LIMIT {
            EVENTS.store(MIDI_EVENT_LIMIT + 1, Release);
            return Err(());
        }
        Ok(())
    }

    pub unsafe fn save(
        &self,
        path: &[u16],
        frames: u32,
        mut backing: Option<Reader>,
        request: u32,
    ) -> Result<(), ()> {
        let count = EVENTS.load(Acquire);
        if count > MIDI_EVENT_LIMIT {
            return Err(());
        }
        let mut writer = unsafe { Writer::create(path, request) }?;
        let mut old = match &mut backing {
            Some(reader) => unsafe { reader.next() }?,
            None => None,
        };
        let mut remaining = MIDI_EVENT_LIMIT - count;
        for index in 0..count as usize {
            let mut event = unsafe { workspace::capture().cast::<Event>().add(index).read() };
            event.frame = event.frame.min(frames - 1);
            while let Some(prior) = old.filter(|prior| prior.frame <= event.frame) {
                unsafe { write_backing(&mut writer, &mut remaining, prior) }?;
                old = unsafe { backing.as_mut().unwrap().next() }?;
            }
            unsafe { writer.write(event) }?;
        }
        while let Some(prior) = old {
            unsafe { write_backing(&mut writer, &mut remaining, prior) }?;
            old = unsafe { backing.as_mut().unwrap().next() }?;
        }
        if let Some(reader) = backing {
            unsafe { reader.close()? };
        }
        unsafe { writer.finish(frames) }
    }
}

unsafe fn write_backing(writer: &mut Writer, remaining: &mut u32, event: Event) -> Result<(), ()> {
    if *remaining == 0 {
        EVENTS.store(MIDI_EVENT_LIMIT + 1, Release);
        return Err(());
    }
    *remaining -= 1;
    unsafe { writer.write(event) }
}

impl Drop for Capture {
    fn drop(&mut self) {
        BUFFER.store(ptr::null_mut(), Relaxed);
    }
}

unsafe fn record(bytes: [u8; 3], port: u32, frame: u32) {
    if port != INPUT_PORT.load(Relaxed) || frame >= MAX_FRAMES {
        return;
    }
    let count = EVENTS.load(Relaxed);
    if count < MIDI_EVENT_LIMIT {
        let buffer = BUFFER.load(Relaxed);
        if buffer.is_null() {
            return;
        }
        unsafe { buffer.add(count as usize).write(Event { frame, bytes }) };
    }
    EVENTS.store((count + 1).min(MIDI_EVENT_LIMIT + 1), Release);
}

// MidiUartRcvMsg has assembled a message and passed its factory check here.
// Capturing at the
// USB endpoint would also record any Looper output sent over USB cable 0.
#[function_offset_hook(
    midi_uart_rcv_msg_task,
    at = midi_uart_message_checked,
    displaced_len = 4,
    guard_sha256 = "14901baee44e3a77e8541c7e201fe6429b21cc0608a27735667bc58a3717d4b6"
)]
unsafe fn looper_din_input() {
    if let Some(frame) = audio::midi_capture_frame(false) {
        unsafe {
            let length = midi_message_length.read();
            let data = midi_message_buffer.address() as *const u8;
            let status = data.add(4).read();
            if matches!(status, 0x80..=0xef) && length == u16::from(data_bytes(status) + 1) {
                let second = if length == 3 { data.add(6).read() } else { 0 };
                record(
                    [status, data.add(5).read(), second],
                    u32::from(status & 15),
                    frame,
                );
            }
        }
    }
    hook_continue()
}

// Route 0 is the host on USB cable 0, plus the Looper's own MIDI OUT task.
// The latter has a distinct task handle, even if it is preempted here.
#[function_entry_hook(din_midi_queue_send)]
unsafe fn looper_usb_input(data: *const u8, length: u32, route: DinMidiRoute) {
    if route == DinMidiRoute::HOST && unsafe { pxCurrentTCB.read() } != OUTPUT_TASK.load(Relaxed) {
        if let Some(frame) = audio::midi_capture_frame(true) {
            let parser = unsafe { &mut *(&raw mut USB_PARSER) };
            for index in 0..length as usize {
                if let Some(bytes) = parser.feed(unsafe { data.add(index).read() }) {
                    unsafe { record(bytes, u32::from(bytes[0] & 15) | 16, frame) };
                }
            }
        }
    }
    hook_continue(data, length, route)
}

pub(super) fn wants_usb() -> bool {
    INPUT_PORT.load(Relaxed) & 16 != 0
}

// A 60-second clip fits in 24 bits at 48 kHz. Keep the original frame
// precision and all message bytes without padding each playback event.
const _: () = assert!(MAX_FRAMES <= 1 << 24);
pub(super) struct ClipEvent {
    frame: [u8; 3],
    bytes: [u8; 3],
}

struct Clip {
    events: workspace::ClipSlot,
    len: usize,
    route: MidiPort,
}

impl Clip {
    unsafe fn load(
        index: usize,
        path: &[u16],
        frames: u32,
        route: MidiPort,
        slots: usize,
    ) -> Result<Self, ()> {
        let mut clip = Self {
            events: workspace::ClipSlot::acquire(slots)?,
            len: 0,
            route,
        };
        let mut file = unsafe { super::smf::Reader::open(path, frames, MIDI_EVENT_LIMIT) }?;
        while let Some(event) = unsafe { file.next()? } {
            if clip.len == MIDI_EVENT_LIMIT as usize {
                return Err(());
            }
            let [a, b, c, _] = event.frame.to_le_bytes();
            let packed = ClipEvent {
                frame: [a, b, c],
                bytes: event.bytes,
            };
            unsafe { clip.events.events().add(clip.len).write(packed) };
            clip.len += 1;
        }
        unsafe { file.close()? };
        LOADED_EVENTS[index].store(clip.len as u32, Relaxed);
        Ok(clip)
    }

    fn event(&self, index: usize) -> Option<Event> {
        (index < self.len).then(|| {
            let packed = unsafe { &*self.events.events().add(index) };
            let [a, b, c] = packed.frame;
            Event {
                frame: u32::from_le_bytes([a, b, c, 0]),
                bytes: packed.bytes,
            }
        })
    }
}

/// Only the storage worker changes this plan. The sender acknowledges
/// withdrawal after releasing its notes and ceasing all access to the plan.
type Clips = [Option<Clip>; PART_COUNT];

pub(super) struct Playback {
    clips: UnsafeCell<Clips>,
    request: u32,
    frames: u32,
    slots: usize,
}

#[unsafe(link_section = ".data.looper")]
static PLAYBACK: AtomicPtr<Playback> = AtomicPtr::new(ptr::null_mut());
#[unsafe(link_section = ".data.looper")]
static SENDER_ACTIVE: AtomicU32 = AtomicU32::new(0);
#[unsafe(link_section = ".data.looper")]
static NEXT_WAKE: AtomicU32 = AtomicU32::new(0);
#[unsafe(link_section = ".data.looper")]
static mut MIDI_WAKE: Option<Semaphore> = None;

struct Edit {
    index: usize,
    at: u32,
    clip: Option<Clip>,
}

#[unsafe(link_section = ".data.looper")]
static EDIT_READY: AtomicU32 = AtomicU32::new(0);
#[unsafe(link_section = ".data.looper")]
static mut PLAY_EDIT: Option<Edit> = None;

pub(super) unsafe fn switch(
    index: usize,
    at: u32,
    path: Option<&[u16]>,
    frames: u32,
    route: MidiPort,
) -> Result<(), ()> {
    let plan = PLAYBACK.load(Acquire);
    if plan.is_null() || edit_pending() {
        return Err(());
    }
    let slots = unsafe { (*plan).slots };
    let clip = match path {
        Some(path) => Some(unsafe { Clip::load(index, path, frames, route, slots) }?),
        None => None,
    };
    unsafe { (&raw mut PLAY_EDIT).write(Some(Edit { index, at, clip })) };
    EDIT_READY.store(1, Release);
    Ok(())
}

pub(super) fn edit_pending() -> bool {
    EDIT_READY.load(Acquire) != 0
}

unsafe fn take_edit() -> Option<Edit> {
    if !edit_pending() {
        return None;
    }
    // Keep the edit pending while it is held by the sender. The next pass
    // can reuse the replacement slot only after the old clip has dropped.
    unsafe { (&mut *(&raw mut PLAY_EDIT)).take() }
}

impl Playback {
    pub const fn new(request: u32, frames: u32, slots: usize) -> Self {
        Self {
            clips: UnsafeCell::new([const { None }; PART_COUNT]),
            request,
            frames,
            slots,
        }
    }

    pub unsafe fn load(
        &mut self,
        index: usize,
        path: &[u16],
        frames: u32,
        route: MidiPort,
    ) -> Result<(), ()> {
        self.clips.get_mut()[index] =
            Some(unsafe { Clip::load(index, path, frames, route, self.slots) }?);
        Ok(())
    }

    pub unsafe fn run(&mut self, run_audio: impl FnOnce() -> Result<(), ()>) -> Result<(), ()> {
        if self.slots == 0 {
            return run_audio();
        }
        let wake = unsafe { sender_wake() }?;
        NEXT_WAKE.store(0, Relaxed);
        PLAYBACK.store(ptr::from_mut(self), Release);
        unsafe { wake.give() };
        let result = run_audio();
        PLAYBACK.store(ptr::null_mut(), Release);
        unsafe { wake.give() };
        while SENDER_ACTIVE.load(Acquire) != 0 {
            unsafe { wake.take(1) };
        }
        drop(unsafe { take_edit() });
        EDIT_READY.store(0, Release);
        result
    }
}

unsafe fn sender_wake() -> Result<&'static Semaphore, ()> {
    unsafe {
        if (&*(&raw const MIDI_WAKE)).is_none() {
            let wake = Semaphore::new_empty().ok_or(())?;
            (&raw mut MIDI_WAKE).write(Some(wake));
            if spawn_task(sender, c"LoopMIDI", 768, ptr::null_mut(), 14).is_err() {
                (&mut *(&raw mut MIDI_WAKE)).take().unwrap().delete();
                return Err(());
            }
        }
        Ok((&*(&raw const MIDI_WAKE)).as_ref().unwrap())
    }
}

pub(super) fn wake_sender() {
    if !PLAYBACK.load(Acquire).is_null() {
        unsafe { (&*(&raw const MIDI_WAKE)).as_ref().unwrap().give() };
    }
}

pub(super) fn audio_advanced(read: u32) {
    if !PLAYBACK.load(Relaxed).is_null() && (read.wrapping_sub(NEXT_WAKE.load(Relaxed)) as i32) >= 0
    {
        unsafe {
            if let Some(wake) = (&*(&raw const MIDI_WAKE)).as_ref() {
                wake.give();
            }
        }
    }
}

unsafe extern "C" fn sender(_: *mut u8) {
    OUTPUT_TASK.store(unsafe { pxCurrentTCB.read() }, Relaxed);
    let wake = unsafe { (&*(&raw const MIDI_WAKE)).as_ref().unwrap() };
    loop {
        unsafe { wake.take(100) };
        let plan = PLAYBACK.load(Acquire);
        if !plan.is_null() && audio::play_requested(unsafe { (*plan).request }) {
            SENDER_ACTIVE.store(1, Release);
            unsafe { dispatch(&*plan, wake) };
            SENDER_ACTIVE.store(0, Release);
        }
    }
}

unsafe fn dispatch(plan: &Playback, wake: &Semaphore) {
    let mut next = [0; PART_COUNT];
    let mut notes = Notes::EMPTY;
    let clips = unsafe { &mut *plan.clips.get() };
    let mut edit = None;
    let mut read = 0u32;
    let mut position = 0u32;
    let mut muted = 0;
    'play: while ptr::eq(PLAYBACK.load(Acquire), plan) && audio::play_requested(plan.request) {
        let Some((end, current_mute)) = audio::midi_play_clock(plan.request) else {
            unsafe { wake.take(10) };
            continue;
        };
        if read == 0 {
            muted = current_mute;
        }
        let mut count = end.wrapping_sub(read);
        if edit.is_none() {
            edit = unsafe { take_edit() };
        }
        // When the output queue falls a loop behind, start at the current
        // repeat rather than sending notes from missed repeats in a burst.
        if count >= plan.frames {
            unsafe { notes.release_all(clips) };
            if edit
                .as_ref()
                .is_some_and(|edit| (end.wrapping_sub(edit.at) as i32) >= 0)
            {
                let update = edit.take().unwrap();
                clips[update.index] = update.clip;
                EDIT_READY.store(0, Release);
            }
            position = (position + count % plan.frames) % plan.frames;
            next = [0; PART_COUNT];
            muted = current_mute;
            count = 0;
            for (index, clip) in clips.iter().enumerate() {
                if let Some(clip) = clip {
                    while clip
                        .event(next[index])
                        .is_some_and(|event| event.frame < position)
                    {
                        next[index] += 1;
                    }
                }
            }
        }
        let mut cursor = end.wrapping_sub(count);
        while count != 0 {
            if edit
                .as_ref()
                .is_some_and(|edit| (cursor.wrapping_sub(edit.at) as i32) >= 0)
            {
                let update = edit.take().unwrap();
                unsafe { notes.release(clips, update.index) };
                next[update.index] = 0;
                clips[update.index] = update.clip;
                EDIT_READY.store(0, Release);
            }
            let chunk = count.min(plan.frames - position);
            let end = position + chunk;
            while let Some((index, event)) = next_event(clips, &next, end) {
                if !audio::play_requested(plan.request) {
                    break 'play;
                }
                if muted & (1 << index) == 0 {
                    unsafe { notes.send(clips, index, event) };
                }
                next[index] += 1;
            }
            cursor = cursor.wrapping_add(chunk);
            position = end;
            count -= chunk;
            if position == plan.frames {
                unsafe { notes.release_all(clips) };
                next = [0; PART_COUNT];
                position = 0;
                muted = current_mute;
            }
        }
        read = end;
        let mut due = plan.frames - position;
        for (index, clip) in clips.iter().enumerate() {
            if muted & (1 << index) == 0 {
                if let Some(event) = clip.as_ref().and_then(|clip| clip.event(next[index])) {
                    due = due.min(event.frame.saturating_sub(position) + 1);
                }
            }
        }
        NEXT_WAKE.store(read.wrapping_add(due), Relaxed);
        unsafe { wake.take(10) };
    }
    unsafe { notes.release_all(clips) };
}

fn next_event(clips: &Clips, next: &[usize; PART_COUNT], end: u32) -> Option<(usize, Event)> {
    clips
        .iter()
        .zip(next)
        .enumerate()
        .filter_map(|(index, (clip, next))| {
            let event = clip.as_ref()?.event(*next)?;
            (event.frame < end).then_some((index, event))
        })
        .min_by_key(|(_, event)| event.frame)
}

struct Notes {
    held: [[u16; 128]; PART_COUNT],
    sustain: u8,
}

impl Notes {
    const EMPTY: Self = Self {
        held: [[0; 128]; PART_COUNT],
        sustain: 0,
    };

    unsafe fn send(&mut self, clips: &Clips, index: usize, event: Event) {
        let Some(clip) = &clips[index] else {
            return;
        };
        let Ok((mut bytes, size)) = event.message() else {
            return;
        };
        let route = clip.route;
        let kind = bytes[0] & 0xf0;
        bytes[0] = kind | route.channel();

        let mut sharing = 0u8;
        for (other, track) in clips.iter().enumerate() {
            if other != index && track.as_ref().is_some_and(|track| track.route == route) {
                sharing |= 1 << other;
            }
        }
        match kind {
            0x80 | 0x90 => {
                let key = usize::from(bytes[1]);
                let others_held = (0..PART_COUNT)
                    .any(|other| sharing & (1 << other) != 0 && self.held[other][key] != 0);
                let own = &mut self.held[index][key];
                if kind == 0x90 && bytes[2] != 0 {
                    if *own == 0 && !others_held {
                        unsafe { send(route, &bytes[..size]) };
                    }
                    *own = own.saturating_add(1);
                } else if *own != 0 {
                    *own -= 1;
                    if *own == 0 && !others_held {
                        unsafe { send(route, &bytes[..size]) };
                    }
                }
            }
            0xb0 if bytes[1] == 64 => {
                if bytes[2] >= 64 {
                    self.sustain |= 1 << index;
                    unsafe { send(route, &bytes[..size]) };
                } else if self.sustain & (1 << index) != 0 {
                    self.sustain &= !(1 << index);
                    if self.sustain & sharing == 0 {
                        unsafe { send(route, &bytes[..size]) };
                    }
                }
            }
            0xb0 if matches!(bytes[1], 120 | 123) => unsafe { self.release(clips, index) },
            _ => unsafe { send(route, &bytes[..size]) },
        }
    }

    unsafe fn release(&mut self, clips: &Clips, index: usize) {
        if self.sustain & (1 << index) != 0 {
            unsafe {
                self.send(
                    clips,
                    index,
                    Event {
                        frame: 0,
                        bytes: [0xb0, 64, 0],
                    },
                )
            };
        }
        for key in 0..128 {
            if self.held[index][key] != 0 {
                self.held[index][key] = 1;
                unsafe {
                    self.send(
                        clips,
                        index,
                        Event {
                            frame: 0,
                            bytes: [0x80, key as u8, 0],
                        },
                    )
                };
            }
        }
    }

    unsafe fn release_all(&mut self, clips: &Clips) {
        for index in 0..PART_COUNT {
            unsafe { self.release(clips, index) };
        }
    }
}

unsafe fn send(route: MidiPort, message: &[u8]) {
    if route.usb() {
        unsafe { usb_midi_queue_send(message.as_ptr(), message.len() as u32, UsbMidiCable::PORT) };
    } else {
        unsafe { din_midi_queue_send(message.as_ptr(), message.len() as u32, DinMidiRoute::HOST) };
    }
}
