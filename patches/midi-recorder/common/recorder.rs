//! Model-independent MIDI take recorder.
//!
//! Hooks on MIDI paths call [`capture`] with the bytes they see. While the
//! recorder runs, complete channel messages are time-stamped with the
//! recorder's sample position and queued in a ring. A low-priority writer task
//! drains the ring into one Standard MIDI File per source, next to the take's
//! WAV files, and finishes the files when recording stops.
//!
//! The including payload provides `super::platform` with the model's state
//! root, clock, project number and file naming.

use super::platform;
use crate::rust::prelude::*;
use core::ptr;
use core::sync::atomic::{AtomicBool, AtomicPtr, AtomicU32, Ordering};

/// Where a captured message came from. Each source gets its own file.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Source {
    /// The MIDI IN jack.
    Din = 0,
    /// The host, on the USB MIDI IN/OUT port (cable 0).
    Usb = 1,
    /// The mixer's own Control Change announcements.
    Mixer = 2,
}

const SOURCES: usize = 3;
/// File name stems, in [`Source`] order. On a model whose recorder numbers
/// its files, as in `TRACK01_NN.wav`, `_NN` follows, NN being the take's
/// project number; then the model's extension.
const STEMS: [&[u8]; SOURCES] = [b"MIDI_IN", b"USB_MIDI", b"MIXER"];
/// Track names written into each file.
const TRACK_NAMES: [&[u8]; SOURCES] = [b"MIDI IN", b"USB MIDI", b"Mixer"];

/// Messages the ring holds while the writer catches up.
const RING: usize = 1024;
/// Bytes buffered per file before writing them to the card.
const TRACK_BUFFER: usize = 512;
/// UTF-16 units kept for the take directory, including the terminator.
const DIRECTORY_UNITS: usize = 192;
/// Units the file name needs after the directory: `\USB_MIDI_NN.mid` and NUL.
const NAME_UNITS: usize = 18;
/// Writer wake-up period while idle, in scheduler ticks.
const WRITER_POLL_TICKS: u32 = 100;
/// Below the recorder stream tasks (10), so MIDI files never delay audio.
const WRITER_PRIORITY: u32 = 9;
/// File-system calls need the deepest stack; 3 KiB as 32-bit words.
const WRITER_STACK_WORDS: u16 = 768;

const KIND_START: u8 = 0x10;
const KIND_STOP: u8 = 0x11;

/// Offset of the MTrk length field in every file this writer creates.
const TRACK_LENGTH_OFFSET: i32 = 18;
/// Tempo the files declare: 500,000 µs per quarter note (120 BPM). With
/// `rate / 2` ticks per quarter note, one tick is one recorded sample.
const TEMPO: u32 = 500_000;

#[derive(Clone, Copy)]
#[repr(C)]
struct Entry {
    /// Recorder position in samples; the start position for a start entry.
    time: u32,
    /// A [`Source`], [`KIND_START`] or [`KIND_STOP`].
    kind: u8,
    /// The message, or the start-slot index for a start entry.
    message: [u8; 3],
}

/// Rebuilds complete channel messages from a byte stream, with running
/// status. System messages, including SysEx and real-time bytes, are skipped.
#[derive(Clone, Copy)]
struct Parser {
    status: u8,
    have: u8,
    data: [u8; 2],
    sysex: bool,
}

impl Parser {
    const fn new() -> Self {
        Self {
            status: 0,
            have: 0,
            data: [0; 2],
            sysex: false,
        }
    }

    fn data_bytes(status: u8) -> u8 {
        match status & 0xf0 {
            0xc0 | 0xd0 => 1,
            _ => 2,
        }
    }

    /// Feeds one byte; returns a complete channel message.
    fn feed(&mut self, byte: u8) -> Option<[u8; 3]> {
        if byte >= 0xf8 {
            // Real-time bytes may appear anywhere and change nothing.
            return None;
        }
        if byte >= 0x80 {
            self.have = 0;
            self.sysex = byte == 0xf0;
            // System common messages cancel running status; their data bytes
            // are then ignored until the next channel status.
            self.status = if byte < 0xf0 { byte } else { 0 };
            return None;
        }
        if self.sysex || self.status == 0 {
            return None;
        }
        self.data[self.have as usize & 1] = byte;
        self.have += 1;
        if self.have < Self::data_bytes(self.status) {
            return None;
        }
        self.have = 0;
        let second = if Self::data_bytes(self.status) == 2 {
            self.data[1]
        } else {
            0
        };
        Some([self.status, self.data[0], second])
    }
}

/// What a start entry hands to the writer.
#[derive(Clone, Copy)]
struct Start {
    project: u32,
    rate: u32,
    directory: [u16; DIRECTORY_UNITS],
}

struct Track {
    /// The open file, or `None` before the source's first message.
    file: Option<File>,
    failed: bool,
    /// Position of the last event written, relative to the take start.
    last: u32,
    /// Bytes after the MTrk length field.
    length: u32,
    fill: usize,
    buffer: [u8; TRACK_BUFFER],
}

/// State the writer task alone touches.
struct Writer {
    active: bool,
    base: u32,
    take: Start,
    tracks: [Track; SOURCES],
}

#[repr(C)]
struct State {
    recording: AtomicBool,
    /// Next ring slot producers fill; advanced inside a critical section.
    head: AtomicU32,
    /// Next ring slot the writer reads.
    tail: AtomicU32,
    /// Messages lost to a full ring during the current take.
    dropped: AtomicU32,
    takes: AtomicU32,
    /// Set before the state is published, so never `None` once it is.
    wake: Option<Semaphore>,
    parsers: [Parser; SOURCES],
    starts: [Start; 2],
    ring: [Entry; RING],
    writer: Writer,
}

/// The recorder's one fixed word, which the platform provides: everything
/// else is allocated from the firmware heap on the first take.
fn root() -> &'static AtomicPtr<u8> {
    platform::root()
}

fn state() -> *mut State {
    root().load(Ordering::Acquire).cast()
}

/// Wakes the writer task.
unsafe fn wake_writer(state: *mut State) {
    if let Some(wake) = unsafe { &(*state).wake } {
        unsafe { wake.give() };
    }
}

/// Allocates the recorder and starts its writer task, once.
unsafe fn ensure_state() -> *mut State {
    let existing = state();
    if !existing.is_null() {
        return existing;
    }
    unsafe {
        let state = pvPortMalloc(core::mem::size_of::<State>()).cast::<State>();
        if state.is_null() {
            return ptr::null_mut();
        }
        // All-zero is a valid idle state for everything but the files: no
        // take, an empty ring and no semaphore yet.
        ptr::write_bytes(state.cast::<u8>(), 0, core::mem::size_of::<State>());
        for track in 0..SOURCES {
            ptr::addr_of_mut!((*state).writer.tracks[track].file).write(None);
        }
        let Some(wake) = Semaphore::new_empty() else {
            vPortFree(state.cast());
            return ptr::null_mut();
        };
        ptr::addr_of_mut!((*state).wake).write(Some(wake));
        // Publish before the task starts: it reads the root.
        root().store(state.cast(), Ordering::Release);
        let spawned = spawn_task(
            writer_task,
            c"MidiRecWrite",
            WRITER_STACK_WORDS,
            ptr::null_mut(),
            WRITER_PRIORITY,
        );
        if spawned.is_err() {
            root().store(ptr::null_mut(), Ordering::Release);
            if let Some(wake) = (*state).wake.take() {
                wake.delete();
            }
            vPortFree(state.cast());
            return ptr::null_mut();
        }
        state
    }
}

/// Starts a take. Called on the recorder control task before the stock
/// start callback runs.
pub unsafe fn record_started() {
    unsafe {
        let state = ensure_state();
        if state.is_null() {
            return;
        }
        let takes = (*state).takes.load(Ordering::Relaxed);
        let slot = (takes & 1) as usize;
        let start = &mut (*state).starts[slot];
        start.project = platform::project_number();
        start.rate = rec_file_rate();
        copy_directory(&mut start.directory[..DIRECTORY_UNITS - NAME_UNITS]);
        (*state).takes.store(takes.wrapping_add(1), Ordering::Relaxed);
        critical_section(|| {
            (*state).parsers = [Parser::new(); SOURCES];
            (*state).dropped.store(0, Ordering::Relaxed);
            push(
                state,
                Entry {
                    time: platform::now(),
                    kind: KIND_START,
                    message: [slot as u8, 0, 0],
                },
            );
            (*state).recording.store(true, Ordering::Release);
        });
        wake_writer(state);
    }
}

/// Ends the take. Called on the recorder control task before the stock stop
/// callback runs.
pub unsafe fn record_stopped() {
    let state = state();
    if state.is_null() {
        return;
    }
    unsafe {
        let was = critical_section(|| {
            let was = (*state).recording.swap(false, Ordering::AcqRel);
            if was {
                // The stop entry must land even when the ring is full, or the
                // writer would never finish the files: overwrite the newest
                // message instead.
                if !push(state, stop_entry()) {
                    let head = (*state).head.load(Ordering::Relaxed);
                    let last = head.wrapping_sub(1) as usize % RING;
                    (*state).ring[last] = stop_entry();
                    (*state).dropped.fetch_add(1, Ordering::Relaxed);
                }
            }
            was
        });
        if was {
            wake_writer(state);
        }
    }
}

fn stop_entry() -> Entry {
    Entry {
        time: unsafe { platform::now() },
        kind: KIND_STOP,
        message: [0; 3],
    }
}

/// Whether a take is recording, for hooks that want to skip work early.
pub fn recording() -> bool {
    let state = state();
    !state.is_null() && unsafe { (*state).recording.load(Ordering::Acquire) }
}

/// Records the channel messages in `bytes` from `source`, stamped with the
/// current recorder position. Safe to call from any task; does nothing while
/// no take is recording.
pub unsafe fn capture(source: Source, bytes: *const u8, length: usize) {
    let state = state();
    if state.is_null() || bytes.is_null() {
        return;
    }
    unsafe {
        if !(*state).recording.load(Ordering::Acquire) {
            return;
        }
        let queued = critical_section(|| {
            let mut queued = false;
            // Recheck inside the critical section: stop may have run meanwhile.
            if (*state).recording.load(Ordering::Relaxed) {
                let time = platform::now();
                let parser = &mut (*state).parsers[source as usize];
                for index in 0..length {
                    if let Some(message) = parser.feed(*bytes.add(index)) {
                        let entry = Entry {
                            time,
                            kind: source as u8,
                            message,
                        };
                        if push(state, entry) {
                            queued = true;
                        } else {
                            (*state).dropped.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            }
            queued
        });
        if queued {
            wake_writer(state);
        }
    }
}

/// Appends to the ring; the caller holds the critical section.
unsafe fn push(state: *mut State, entry: Entry) -> bool {
    unsafe {
        let head = (*state).head.load(Ordering::Relaxed);
        let tail = (*state).tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) as usize >= RING {
            return false;
        }
        (*state).ring[head as usize % RING] = entry;
        (*state).head.store(head.wrapping_add(1), Ordering::Release);
        true
    }
}

unsafe extern "C" fn writer_task(_: *mut u8) {
    loop {
        let state = state();
        unsafe {
            if let Some(wake) = &(*state).wake {
                wake.take(WRITER_POLL_TICKS);
            }
            drain(state);
        }
    }
}

unsafe fn drain(state: *mut State) {
    unsafe {
        loop {
            let tail = (*state).tail.load(Ordering::Relaxed);
            if tail == (*state).head.load(Ordering::Acquire) {
                return;
            }
            let entry = (*state).ring[tail as usize % RING];
            (*state).tail.store(tail.wrapping_add(1), Ordering::Release);
            let writer = &mut (*state).writer;
            match entry.kind {
                KIND_START => {
                    if writer.active {
                        finish(writer, entry.time, 0);
                    }
                    writer.take = (*state).starts[entry.message[0] as usize & 1];
                    writer.base = entry.time;
                    writer.active = true;
                    for track in writer.tracks.iter_mut() {
                        track.failed = false;
                    }
                }
                KIND_STOP => {
                    if writer.active {
                        let dropped = (*state).dropped.load(Ordering::Relaxed);
                        finish(writer, entry.time, dropped);
                    }
                }
                source if (source as usize) < SOURCES && writer.active => {
                    event(writer, source as usize, entry.time, entry.message);
                }
                _ => {}
            }
        }
    }
}

/// Sample offset of `time` within the take.
fn relative(writer: &Writer, time: u32) -> u32 {
    let offset = time.wrapping_sub(writer.base);
    // A position from before the start (the counter is rewound as the take
    // starts) counts as the first sample.
    if offset > u32::MAX / 2 { 0 } else { offset }
}

unsafe fn event(writer: &mut Writer, source: usize, time: u32, message: [u8; 3]) {
    let at = relative(writer, time);
    let take = writer.take;
    let track = &mut writer.tracks[source];
    if track.failed {
        return;
    }
    if track.file.is_none() && !unsafe { open(track, &take, source) } {
        return;
    }
    let delta = at.saturating_sub(track.last);
    track.last = track.last.max(at);
    let length = 1 + Parser::data_bytes(message[0]) as usize;
    unsafe {
        put_delta(track, delta);
        put(track, &message[..length]);
    }
}

unsafe fn open(track: &mut Track, take: &Start, source: usize) -> bool {
    let mut path = [0u16; DIRECTORY_UNITS];
    let mut length = 0;
    while length < DIRECTORY_UNITS - NAME_UNITS && take.directory[length] != 0 {
        path[length] = take.directory[length];
        length += 1;
    }
    if length == 0 {
        track.failed = true;
        return false;
    }
    let mut name = [0u8; NAME_UNITS];
    let mut used = 0;
    for &byte in [b"\\" as &[u8], STEMS[source]].iter().flat_map(|part| part.iter()) {
        name[used] = byte;
        used += 1;
    }
    if platform::NUMBERED_FILES {
        let project = take.project.min(99);
        name[used] = b'_';
        name[used + 1] = b'0' + (project / 10) as u8;
        name[used + 2] = b'0' + (project % 10) as u8;
        used += 3;
    }
    for &byte in platform::EXTENSION {
        name[used] = byte;
        used += 1;
    }
    for index in 0..used {
        path[length + index] = name[index] as u16;
    }
    path[length + used] = 0;
    let Ok(file) = (unsafe { File::create(path.as_ptr()) }) else {
        track.failed = true;
        return false;
    };
    track.file = Some(file);
    track.last = 0;
    track.length = 0;
    track.fill = 0;
    // Header chunk: format 0, one track, rate / 2 ticks per quarter note.
    let division = (take.rate / 2).min(0x7fff) as u16;
    unsafe {
        put_raw(track, b"MThd\0\0\0\x06\0\0\0\x01");
        put_raw(track, &division.to_be_bytes());
        put_raw(track, b"MTrk\0\0\0\0");
        let name = TRACK_NAMES[source];
        put(track, &[0, 0xff, 0x03, name.len() as u8]);
        put(track, name);
        put(track, &[0, 0xff, 0x51, 0x03]);
        put(track, &TEMPO.to_be_bytes()[1..]);
    }
    true
}

/// Ends every open file of the take: optional dropped-message note, End of
/// Track at the stop position, then the MTrk length.
unsafe fn finish(writer: &mut Writer, time: u32, dropped: u32) {
    let at = relative(writer, time);
    writer.active = false;
    for track in writer.tracks.iter_mut() {
        if track.file.is_none() {
            continue;
        }
        unsafe {
            if !track.failed {
                let end = at.max(track.last);
                if dropped != 0 {
                    put_delta(track, end - track.last);
                    put_dropped_note(track, dropped);
                    track.last = end;
                }
                put_delta(track, end - track.last);
                put(track, &[0xff, 0x2f, 0x00]);
                flush(track);
            }
            let Some(mut file) = track.file.take() else {
                continue;
            };
            if !track.failed && file.seek_from_start(TRACK_LENGTH_OFFSET).is_ok() {
                let _ = file.write_all(&track.length.to_be_bytes());
            }
            let _ = file.close();
        }
    }
}

/// A text event saying how many messages the ring had to drop.
unsafe fn put_dropped_note(track: &mut Track, dropped: u32) {
    let mut text = [0u8; 32];
    let prefix = b"Dropped ";
    let mut used = 0;
    for &byte in prefix {
        text[used] = byte;
        used += 1;
    }
    let mut digits = [0u8; 10];
    let mut count = 0;
    let mut value = dropped;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        text[used] = digits[count];
        used += 1;
    }
    for &byte in b" messages" {
        text[used] = byte;
        used += 1;
    }
    unsafe {
        put(track, &[0xff, 0x01, used as u8]);
        put(track, &text[..used]);
    }
}

unsafe fn put_delta(track: &mut Track, delta: u32) {
    let mut bytes = [0u8; 5];
    let mut count = 0;
    let mut value = delta;
    loop {
        bytes[4 - count] = (value & 0x7f) as u8 | if count == 0 { 0 } else { 0x80 };
        count += 1;
        value >>= 7;
        if value == 0 {
            break;
        }
    }
    unsafe { put(track, &bytes[5 - count..]) };
}

/// Appends track data, counted in the MTrk length.
unsafe fn put(track: &mut Track, bytes: &[u8]) {
    track.length = track.length.wrapping_add(bytes.len() as u32);
    unsafe { put_raw(track, bytes) };
}

unsafe fn put_raw(track: &mut Track, bytes: &[u8]) {
    for &byte in bytes {
        if track.fill == TRACK_BUFFER {
            unsafe { flush(track) };
        }
        if track.failed {
            return;
        }
        track.buffer[track.fill] = byte;
        track.fill += 1;
    }
}

unsafe fn flush(track: &mut Track) {
    if track.fill == 0 || track.failed {
        track.fill = 0;
        return;
    }
    let written = match &mut track.file {
        Some(file) => unsafe { file.write_all(&track.buffer[..track.fill]) }.is_ok(),
        None => false,
    };
    if !written {
        track.failed = true;
    }
    track.fill = 0;
}

/// Copies the take's folder, NUL-terminated, truncating if needed.
unsafe fn copy_directory(output: &mut [u16]) {
    let source = recording_date_directory.address() as *const u16;
    let last = output.len() - 1;
    for index in 0..last {
        let unit = unsafe { ptr::read_volatile(source.add(index)) };
        output[index] = unit;
        if unit == 0 {
            return;
        }
    }
    output[last] = 0;
}
