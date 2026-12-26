//! AudioProcess moves blocks between the firmware planes and the shared ring.
//! The lower-priority storage task owns file handles and publishes the rings.
use core::ptr;
use core::sync::atomic::{
    AtomicBool, AtomicPtr, AtomicU32,
    Ordering::{Acquire, Relaxed, Release},
};

use super::{
    project::{Folder, MidiPort, ProjectPage, SavedPart, SavedProject},
    wave::{self, Format, Wave, write_header},
    *,
};

const RATE: u32 = 48_000;
pub(super) const BLOCK: u32 = 64;
pub(super) const CAPACITY: u32 = 4096;
const fn capture_frames(format: Format) -> u32 {
    match format {
        Format::Mono => workspace::RING_SAMPLES,
        Format::Stereo => workspace::RING_SAMPLES / 2,
    }
}

const LOAD_CHUNK: u32 = 1024;
pub(super) const SCALE: f32 = 2_147_483_648.0;
pub(super) const MIN_FRAMES: u32 = RATE / 4;
pub(super) const MAX_FRAMES: u32 = RATE * 60;
const KIND: u32 = 7;
const PLAY: u32 = 1;
const RECORD: u32 = 2;
const FINISH: u32 = 3;
const BROWSE: u32 = 4;
const SELECT: u32 = 5;
const NEW: u32 = 6;
const MODIFY: u32 = 7;

#[derive(Clone, Copy)]
pub(super) enum Change {
    Save,
    Undo,
    Clear(u8),
}

#[derive(Clone, Copy)]
pub(super) struct Controls {
    levels: [u8; PART_COUNT],
    sources: [u8; PART_COUNT],
    inputs: [MidiPort; PART_COUNT],
    outputs: [MidiPort; PART_COUNT],
    muted: u8,
}

impl Controls {
    const DEFAULT: Self = Self {
        levels: [10; PART_COUNT],
        sources: [1, 2, 3, 4],
        inputs: [MidiPort::DEFAULT; PART_COUNT],
        outputs: [MidiPort::DEFAULT; PART_COUNT],
        muted: 0,
    };

    fn from_state(state: &State) -> Self {
        let mut muted = 0;
        for (index, part) in state.take.parts.iter().enumerate() {
            muted |= u8::from(part.muted) << index;
        }
        Self {
            levels: state.take.parts.map(|part| part.level),
            sources: state.take.parts.map(|part| part.source),
            inputs: state
                .take
                .parts
                .map(|part| MidiPort::new(part.input_usb, part.input_channel)),
            outputs: state
                .take
                .parts
                .map(|part| MidiPort::new(part.output_usb, part.output_channel)),
            muted,
        }
    }

    fn apply(self, project: &mut SavedProject) {
        for (index, part) in project.parts.iter_mut().enumerate() {
            part.level = self.levels[index];
            part.muted = self.muted & (1 << index) != 0;
            if part.revision == 0 {
                part.source = self.sources[index];
            }
            part.input = self.inputs[index];
            part.output = self.outputs[index];
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct History {
    index: usize,
    before: SavedPart,
    after: SavedPart,
    undone: bool,
}

impl History {
    fn new(index: usize, mut before: SavedPart, after: SavedPart) -> Self {
        if before.revision == 0 {
            before.source = after.source;
        }
        Self {
            index,
            before,
            after,
            undone: false,
        }
    }

    fn toggle(self, project: &mut SavedProject) -> Self {
        let part = &mut project.parts[self.index];
        let target = if self.undone { self.after } else { self.before };
        part.revision = target.revision;
        part.source = target.source;
        Self {
            undone: !self.undone,
            ..self
        }
    }
}

pub(super) fn update_edit(state: &mut State, project: SavedProject, history: History, now: u32) {
    let index = history.index;
    let media = project.parts[index];
    state.take.parts[index].source = media.source;
    state.take.parts[index].passes = u8::from(media.revision != 0);
    state.undo_part = index;
    state.can_undo = true;
    state.redo = history.undone;
    state.show_status(
        if history.undone {
            Status::Undo
        } else {
            Status::Redo
        },
        now,
    );
}

#[derive(Clone, Copy)]
pub(super) enum ProjectCommand {
    Browse {
        anchor: Option<Folder>,
        reverse: bool,
    },
    Select(Folder),
    New,
    Modify(Change, Folder, u32, Controls),
}

#[derive(Clone, Copy)]
pub(super) enum ProjectReply {
    Page(ProjectPage),
    Selected(Folder, SavedProject),
    Edited(SavedProject, History),
    Saved(SavedProject, Change),
    Empty,
    Unavailable,
}

// UI publishes the arguments before REQUEST. The worker publishes its reply
// before releasing BUSY. A cancelled request keeps its slot until that release.
#[unsafe(link_section = ".data.looper")]
static BUSY: AtomicBool = AtomicBool::new(false);
#[unsafe(link_section = ".data.looper")]
static mut PROJECT_COMMAND: ProjectCommand = ProjectCommand::New;
#[unsafe(link_section = ".data.looper")]
static mut PROJECT_REPLY: ProjectReply = ProjectReply::Unavailable;
#[unsafe(link_section = ".data.looper")]
static mut SAVED_FOLDER: Folder = Folder::DEMO;
#[unsafe(link_section = ".data.looper")]
static mut CREATED_PROJECT: SavedProject = SavedProject::EMPTY;

// The worker publishes the durable edit before scheduling the audible switch.
// The UI can consume it after playback stops even if the boundary never ran.
#[unsafe(link_section = ".data.looper")]
static mut COMMITTED_EDIT: Option<(SavedProject, History, bool)> = None;

// The UI publishes the first take's settings with its RECORD request.
#[unsafe(link_section = ".data.looper")]
static mut RECORD_CONTROLS: Controls = Controls::DEFAULT;
#[unsafe(link_section = ".data.looper")]
static mut PLAY_CONTROLS: Controls = Controls::DEFAULT;
#[unsafe(link_section = ".data.looper")]
static LEVELS: [AtomicU32; PART_COUNT] = [const { AtomicU32::new(10) }; PART_COUNT];

pub(super) fn project_command(command: ProjectCommand) -> bool {
    if REQUEST.load(Relaxed) & KIND != 0
        || BUSY.load(Acquire)
        || WORKING.load(Acquire) != 0
        || COMMIT_PENDING.load(Acquire) != 0
        || !unsafe { ensure_worker() }
    {
        return false;
    }
    let kind = match command {
        ProjectCommand::Browse { .. } => BROWSE,
        ProjectCommand::Select(_) => SELECT,
        ProjectCommand::New => NEW,
        ProjectCommand::Modify(..) => MODIFY,
    };
    unsafe { (&raw mut PROJECT_COMMAND).write(command) };
    CANCEL_COMMAND.store(0, Relaxed);
    BUSY.store(true, Relaxed);
    start_request(kind);
    true
}

fn project_request() -> bool {
    matches!(REQUEST.load(Relaxed) & KIND, BROWSE | SELECT | NEW | MODIFY)
}

pub(super) fn project_busy() -> bool {
    project_request() || BUSY.load(Acquire)
}

pub(super) fn project_reply() -> Option<&'static ProjectReply> {
    if !project_request() || BUSY.load(Acquire) {
        return None;
    }
    let reply = unsafe { &*(&raw const PROJECT_REPLY) };
    REQUEST.store(REQUEST.load(Relaxed) & !KIND, Release);
    Some(reply)
}

macro_rules! counter {
    ($($name:ident),+) => {$(
        #[unsafe(link_section = ".data.looper")]
        static $name: AtomicU32 = AtomicU32::new(0);
    )+};
}
counter!(
    REQUEST,
    ACTIVE,
    FAILED,
    SAVED,
    SOURCE,
    OVERRUN,
    RESTART,
    LENGTH,
    POSITION,
    READ,
    WRITTEN,
    MUTED,
    MUTE_REQUEST,
    CAPTURE_PART,
    UI_GENERATION,
    RECORD_GENERATION,
    REQUEST_MEDIA,
    COMMIT_MEDIA,
    COMMIT_PENDING,
    PLAY_APPLIED,
    WORKING,
    MEDIA_SERIAL,
    CANCEL_COMMAND,
    PLAYBACK_UNDERRUNS,
    PLAYBACK_MIN_FILL,
    CAPTURE_OVERRUNS,
    STORAGE_MAX_TICKS,
    MIX_MAX_TICKS
);
#[path = "overdub.rs"]
mod overdub;

#[unsafe(link_section = ".data.looper")]
static RING: AtomicPtr<f32> = AtomicPtr::new(ptr::null_mut());

#[unsafe(link_section = ".data.looper")]
static PLAY_RINGS: [AtomicPtr<f32>; PART_COUNT] =
    [const { AtomicPtr::new(ptr::null_mut()) }; PART_COUNT];

pub(super) fn storage_call<T>(operation: impl FnOnce() -> T) -> T {
    let start = unsafe { xTickCount.read() };
    let result = operation();
    STORAGE_MAX_TICKS.fetch_max(unsafe { xTickCount.read() }.wrapping_sub(start), Relaxed);
    result
}

// Only the UI task creates the worker. Its semaphore is never deleted while
// the worker can use it. A failed spawn gives ownership back to the UI.
#[unsafe(link_section = ".data.looper")]
static mut WAKE: Option<Semaphore> = None;

fn playable() -> bool {
    unsafe { sd_card_reader_mode.read() == 0 && rec_mode.read() == 0 }
}

pub(super) fn play_stop(state: &mut State, now: u32) {
    match REQUEST.load(Relaxed) & KIND {
        PLAY => {
            stop_and_save(state);
            return;
        }
        RECORD => {
            finish(state, now, false);
            return;
        }
        FINISH | BROWSE | SELECT | NEW | MODIFY => return,
        _ => {}
    }
    if BUSY.load(Acquire)
        || WORKING.load(Acquire) != 0
        || COMMIT_PENDING.load(Acquire) != 0
        || state.save_on_stop
        || !unsafe { ensure_worker() }
    {
        state.show_status(Status::ClipUnavailable, now);
        return;
    }
    start_playback(state);
    state.show_status(Status::LoadingClip, now);
}

pub(super) fn stop_and_save(state: &mut State) {
    if REQUEST.load(Relaxed) & KIND == PLAY {
        if PLAY_APPLIED.load(Relaxed) != 0 {
            sync_mutes(state, MUTED.load(Relaxed) as u8);
        }
        state.save_on_stop |= state.project_dirty;
    }
    state.stop();
    state.status = Status::None;
}

pub(super) fn modify(state: &State, change: Change) -> bool {
    let (Some(folder), Some(generation)) = (state.project, state.project_generation) else {
        return false;
    };
    if WORKING.load(Acquire) != 0 || COMMIT_PENDING.load(Acquire) != 0 {
        return false;
    }
    project_command(ProjectCommand::Modify(
        change,
        folder,
        generation,
        Controls::from_state(state),
    ))
}

pub(super) fn undo(state: &State) {
    if !state.can_undo {
        return;
    }
    match REQUEST.load(Relaxed) & KIND {
        0 => {
            modify(state, Change::Undo);
        }
        PLAY => overdub::undo(),
        _ => {}
    }
}

fn start_playback(state: &State) {
    let mut muted = 0;
    unsafe { (&raw mut PLAY_CONTROLS).write(Controls::from_state(state)) };
    for (index, part) in state.take.parts.iter().enumerate() {
        muted |= u32::from(part.muted) << index;
        LEVELS[index].store(u32::from(part.level), Relaxed);
    }
    UI_GENERATION.store(state.project_generation.unwrap_or(0), Relaxed);
    PLAY_APPLIED.store(0, Relaxed);
    MUTED.store(muted, Relaxed);
    MUTE_REQUEST.store(muted, Relaxed);
    start_request(PLAY);
}

pub(super) fn record(state: &mut State, now: u32) {
    match REQUEST.load(Relaxed) & KIND {
        RECORD => {
            finish(state, now, true);
            return;
        }
        PLAY if PLAY_APPLIED.load(Relaxed) == 0 || overdub::toggle() => return,
        FINISH => return,
        _ => {}
    }
    let index = state.target;
    let source = state.take.parts[index].source;
    if BUSY.load(Acquire) || !(1..=MIDI_SOURCE).contains(&source) || !unsafe { ensure_worker() } {
        state.show_status(Status::CaptureUnavailable, now);
        return;
    }
    state.capture_part = index;
    match REQUEST.load(Relaxed) & KIND {
        PLAY => overdub::queue(index, source),
        0 if WORKING.load(Acquire) != 0
            || COMMIT_PENDING.load(Acquire) != 0
            || state.save_on_stop =>
        {
            return;
        }
        0 if state.take.length != 0 => {
            overdub::queue(index, source);
            start_playback(state);
            state.show_status(Status::LoadingClip, now);
        }
        0 => {
            midi::reset_count();
            RECORD_GENERATION.store(state.project_generation.unwrap_or(0), Relaxed);
            CAPTURE_PART.store(index as u32, Relaxed);
            SOURCE.store(u32::from(source), Relaxed);
            unsafe { (&raw mut RECORD_CONTROLS).write(Controls::from_state(state)) };
            start_request(RECORD);
            state.show_status(Status::PreparingCapture, now);
        }
        _ => {}
    }
}

fn start_request(kind: u32) {
    let sequence = (REQUEST.load(Relaxed) & !KIND)
        .wrapping_add(KIND + 1)
        .max(KIND + 1);
    REQUEST_MEDIA.store(MEDIA_SERIAL.load(Relaxed), Relaxed);
    REQUEST.store(sequence | kind, Release);
    unsafe { (&*(&raw const WAKE)).as_ref().unwrap().give() };
}

fn finish(state: &mut State, now: u32, restart: bool) {
    RESTART.store(u32::from(restart), Relaxed);
    let request = REQUEST.load(Relaxed);
    REQUEST.store((request & !KIND) | FINISH, Release);
    state.show_status(Status::SavingTake, now);
}

unsafe fn ensure_worker() -> bool {
    unsafe {
        if (&*(&raw const WAKE)).is_some() {
            return true;
        }
        let Some(wake) = Semaphore::new_empty() else {
            return false;
        };
        (&raw mut WAKE).write(Some(wake));
        if spawn_task(worker, c"LoopSD", 2048, ptr::null_mut(), 12).is_err() {
            (&mut *(&raw mut WAKE)).take().unwrap().delete();
            return false;
        }
        true
    }
}

pub(super) fn media_changed() {
    let request = REQUEST.load(Relaxed);
    if project_request() && BUSY.load(Acquire) {
        CANCEL_COMMAND.store(request, Release);
    }
    MEDIA_SERIAL.fetch_add(1, Release);
    REQUEST.store(request & !KIND, Release);
    midi::wake_sender();
}

pub(super) fn same_media(request: u32) -> bool {
    REQUEST.load(Acquire) & !KIND == request & !KIND
        && REQUEST_MEDIA.load(Relaxed) == MEDIA_SERIAL.load(Acquire)
}

pub(super) fn can_commit(request: u32) -> bool {
    playable()
        && unsafe { fs_ready() } != 0
        && REQUEST.load(Acquire) & KIND != 0
        && same_media(request)
}

pub(super) fn stop() {
    let request = REQUEST.load(Relaxed);
    if !matches!(request & KIND, BROWSE | SELECT | NEW | MODIFY) {
        REQUEST.store(request & !KIND, Release);
        if request & KIND == PLAY {
            midi::wake_sender();
        }
    }
}

pub(super) fn update(state: &mut State, now: u32) -> bool {
    let request = REQUEST.load(Relaxed);
    let kind = request & KIND;
    if kind == 0 {
        if WORKING.load(Acquire) != 0 {
            return false;
        }
        let changed = apply_commit(state, now);
        if state.save_on_stop {
            state.save_on_stop = false;
            if !modify(state, Change::Save) {
                state.show_status(Status::SaveFailed, now);
                return true;
            }
        }
        return changed;
    }
    if project_request() {
        return false;
    }
    let sequence = request & !KIND;
    if FAILED.load(Acquire) == sequence {
        state.stop();
        state.show_status(
            if kind == PLAY {
                Status::ClipUnavailable
            } else {
                midi::failure_status()
            },
            now,
        );
        return true;
    }
    if kind != PLAY {
        return update_capture(state, now, sequence, kind);
    }
    if ACTIVE.load(Acquire) != request {
        let changed = state.status != Status::LoadingClip;
        state.status = Status::LoadingClip;
        return changed;
    }
    let length = LENGTH.load(Relaxed);
    let position = POSITION.load(Relaxed);
    let phase = (position * 24 / length) as u8;
    let seconds = position / RATE;
    let muted = MUTED.load(Relaxed) as u8;
    let pending = muted ^ MUTE_REQUEST.load(Relaxed) as u8;
    let starting = PLAY_APPLIED.swap(1, Relaxed) == 0;
    if starting {
        let project = unsafe { (&raw const CREATED_PROJECT).read() };
        let loaded = project.take();
        if state.project_generation != Some(project.generation) {
            state.project_dirty = false;
            state.can_undo = false;
            state.redo = false;
            state.take = loaded;
        } else {
            for (part, saved) in state.take.parts.iter_mut().zip(loaded.parts) {
                part.source = saved.source;
                if saved.passes == 0 || part.passes == 0 {
                    part.passes = saved.passes;
                }
            }
            state.take.length = loaded.length;
        }
        state.project_generation = Some(project.generation);
    }
    let (transport, finished) = overdub::update(state, now);
    let mut changed = starting
        || finished
        || state.transport != transport
        || state.phase != phase
        || state.elapsed_seconds != seconds
        || state.pending_mute != pending;
    if state.status == Status::LoadingClip {
        state.status = Status::None;
        changed = true;
    }
    state.transport = transport;
    state.phase = phase;
    state.elapsed_seconds = seconds;
    state.pending_mute = pending;
    for (level, part) in LEVELS.iter().zip(&state.take.parts) {
        level.store(u32::from(part.level), Relaxed);
    }
    sync_mutes(state, muted) || changed
}

fn sync_mutes(state: &mut State, muted: u8) -> bool {
    let mut changed = false;
    for (index, part) in state.take.parts.iter_mut().enumerate() {
        let value = muted & (1 << index) != 0;
        changed |= part.muted != value;
        part.muted = value;
    }
    state.project_dirty |= changed;
    changed
}

fn publish_commit(project: SavedProject, history: History, edited: bool) {
    unsafe { (&raw mut COMMITTED_EDIT).write(Some((project, history, edited))) };
    COMMIT_MEDIA.store(REQUEST_MEDIA.load(Relaxed), Relaxed);
    COMMIT_PENDING.store(1, Release);
}

fn apply_commit(state: &mut State, now: u32) -> bool {
    if COMMIT_PENDING.swap(0, Acquire) == 0
        || COMMIT_MEDIA.load(Relaxed) != MEDIA_SERIAL.load(Relaxed)
    {
        return false;
    }
    let (project, history, edited) = unsafe { (&raw const COMMITTED_EDIT).read() }.unwrap();
    state.project_generation = Some(project.generation);
    if edited {
        update_edit(state, project, history, now);
    } else {
        let index = history.index;
        state.take.parts[index].source = project.parts[index].source;
        state.take.parts[index].passes = state.take.parts[index].passes.saturating_add(1);
        state.undo_part = index;
        state.can_undo = true;
        state.redo = false;
        state.show_status(Status::TakeSaved, now);
    }
    true
}

fn update_capture(state: &mut State, now: u32, sequence: u32, kind: u32) -> bool {
    if SAVED.load(Acquire) == sequence {
        let restart = kind == FINISH && RESTART.load(Relaxed) != 0;
        state.project = Some(unsafe { (&raw const SAVED_FOLDER).read() });
        state.stop();
        let project = unsafe { (&raw const CREATED_PROJECT).read() };
        state.take = project.take();
        state.project_generation = Some(project.generation);
        state.project_dirty = false;
        state.can_undo = true;
        state.redo = false;
        state.undo_part = state.capture_part;
        state.show_status(Status::TakeSaved, now);
        if restart {
            play_stop(state, now);
        }
        return true;
    }
    let active = ACTIVE.load(Acquire) == sequence | RECORD;
    let (transport, status) = if kind == FINISH || (active && WRITTEN.load(Relaxed) == MAX_FRAMES) {
        (Transport::Stopped, Status::SavingTake)
    } else if active {
        (Transport::Recording, Status::None)
    } else {
        (Transport::Stopped, Status::PreparingCapture)
    };
    let seconds = if transport == Transport::Recording {
        WRITTEN.load(Relaxed) / RATE
    } else {
        0
    };
    let changed =
        state.transport != transport || state.status != status || state.elapsed_seconds != seconds;
    state.transport = transport;
    state.status = status;
    state.elapsed_seconds = seconds;
    changed
}

pub(super) fn mute(state: &mut State, index: usize) {
    let part = &mut state.take.parts[index];
    if part.passes == 0 {
        return;
    }
    if REQUEST.load(Relaxed) & KIND == PLAY {
        MUTE_REQUEST.fetch_xor(1 << index, Relaxed);
    } else if state.transport == Transport::Stopped {
        part.muted = !part.muted;
        state.project_dirty = true;
    }
}

#[function_entry_hook(dsp_live_ainr_veneer)]
unsafe fn looper_output(input: *mut f32, output: *mut f32, plane: u32) -> u32 {
    let result = hook_continue(input, output, plane);
    let request = REQUEST.load(Acquire);
    if request & KIND == PLAY
        && ACTIVE.load(Acquire) == request
        && plane == 1
        && input == output
        && output
            == dsp_live_ainr_planes
                .address()
                .wrapping_add(BLOCK as usize * 4) as *mut f32
        && playable()
    {
        let start = unsafe { xTickCount.read() };
        unsafe { mix_block(output) };
        MIX_MAX_TICKS.fetch_max(unsafe { xTickCount.read() }.wrapping_sub(start), Relaxed);
    }
    result
}

#[function_entry_hook(dsp_live_frame_mixer)]
unsafe fn looper_input() {
    let request = REQUEST.load(Acquire);
    if request & KIND == RECORD && ACTIVE.load(Acquire) == request && playable() {
        let written = WRITTEN.load(Relaxed);
        if written < MAX_FRAMES {
            let source = SOURCE.load(Relaxed) as u8;
            let format = Format::for_source(source);
            let capacity = capture_frames(format);
            if source == MIDI_SOURCE {
                WRITTEN.store(written + BLOCK, Release);
            } else if written.wrapping_sub(READ.load(Acquire)) <= capacity - BLOCK {
                let ring = RING.load(Relaxed);
                let channels = format.channels();
                let destination =
                    ring.wrapping_add(((written & (capacity - 1)) * channels) as usize);
                unsafe { wave::capture_block(source, destination) };
                WRITTEN.store(written + BLOCK, Release);
            } else {
                CAPTURE_OVERRUNS.fetch_add(1, Relaxed);
                OVERRUN.store(1, Release);
            }
        }
    } else if request & KIND == PLAY && ACTIVE.load(Acquire) == request {
        unsafe { overdub::tap_input() };
    }
    hook_continue()
}

pub(super) fn midi_capture_frame(usb: bool) -> Option<u32> {
    let request = REQUEST.load(Acquire);
    if ACTIVE.load(Acquire) != request || midi::wants_usb() != usb {
        return None;
    }
    match request & KIND {
        RECORD if SOURCE.load(Relaxed) == u32::from(MIDI_SOURCE) => Some(WRITTEN.load(Acquire)),
        PLAY => overdub::midi_capture_frame(),
        _ => None,
    }
}

pub(super) fn play_requested(request: u32) -> bool {
    REQUEST.load(Acquire) == request
}

pub(super) fn midi_play_clock(request: u32) -> Option<(u32, u32)> {
    if REQUEST.load(Acquire) != request || ACTIVE.load(Acquire) != request {
        return None;
    }
    loop {
        let read = READ.load(Acquire);
        let muted = MUTED.load(Relaxed);
        if read == READ.load(Acquire) {
            return Some((read, muted));
        }
    }
}

#[derive(Clone, Copy)]
struct MixLane {
    ring: *const f32,
    channels: usize,
    scale: f32,
}

unsafe fn mix_block(right: *mut f32) {
    let read = READ.load(Relaxed);
    let fill = WRITTEN.load(Acquire).wrapping_sub(read);
    PLAYBACK_MIN_FILL.fetch_min(fill, Relaxed);
    if fill < BLOCK {
        PLAYBACK_UNDERRUNS.fetch_add(1, Relaxed);
        return;
    }
    let left = dsp_live_ainr_planes.address() as *mut f32;
    let length = LENGTH.load(Relaxed);
    let layout = unsafe { (&raw const PLAY_LAYOUT).read() };
    let mut position = POSITION.load(Relaxed);
    let mut muted = MUTED.load(Relaxed);
    let levels = LEVELS.each_ref().map(|level| level.load(Relaxed));
    unsafe { overdub::capture_block(position, length) };
    // Capacity and block size are powers of two. Each output block occupies
    // one contiguous range of the PCM rings, even when the source loop wraps.
    let slot = (read & layout.mask()) as usize;
    let mut offset = 0;
    while offset < BLOCK {
        let count = (BLOCK - offset).min(length - position);
        let mut lanes = [MixLane {
            ring: ptr::null(),
            channels: 0,
            scale: 0.0,
        }; PART_COUNT];
        let mut active = 0;
        for (index, format) in layout.formats.iter().enumerate() {
            if muted & (1 << index) != 0 || levels[index] == 0 {
                continue;
            }
            let Some(format) = format else { continue };
            let ring = PLAY_RINGS[index].load(Acquire);
            if !ring.is_null() {
                let channels = format.channels() as usize;
                lanes[active] = MixLane {
                    ring: ring.wrapping_add((slot + offset as usize) * channels),
                    channels,
                    scale: SCALE * (levels[index] as f32 * 0.1),
                };
                active += 1;
            }
        }
        for frame in 0..count as usize {
            let mut l = 0.0;
            let mut r = 0.0;
            for lane in &lanes[..active] {
                let samples = unsafe { lane.ring.add(frame * lane.channels) };
                l += unsafe { samples.read() } * lane.scale;
                r += unsafe { samples.add(lane.channels - 1).read() } * lane.scale;
            }
            unsafe {
                *left.add(offset as usize + frame) += l;
                *right.add(offset as usize + frame) += r;
            }
        }
        offset += count;
        position += count;
        if position == length {
            position = 0;
            muted = MUTE_REQUEST.load(Relaxed);
        }
    }
    POSITION.store(position, Relaxed);
    MUTED.store(muted, Relaxed);
    let read = read.wrapping_add(BLOCK);
    READ.store(read, Release);
    midi::audio_advanced(read);
    overdub::audible(read);
}

unsafe extern "C" fn worker(_: *mut u8) {
    let wake = unsafe { (&*(&raw const WAKE)).as_ref().unwrap() };
    let mut handled = 0;
    let mut folder = Some(Folder::DEMO);
    let mut history = None;
    let mut media = 0;
    loop {
        let request = REQUEST.load(Acquire);
        let serial = MEDIA_SERIAL.load(Acquire);
        if serial != media {
            folder = Some(Folder::DEMO);
            history = None;
            media = serial;
        }
        let sequence = request & !KIND;
        let kind = request & KIND;
        if kind == 0 && CANCEL_COMMAND.load(Acquire) & !KIND == sequence && sequence != 0 {
            // The card event withdrew the command before the worker claimed it.
            CANCEL_COMMAND.store(0, Relaxed);
            BUSY.store(false, Release);
            refresh();
        } else if sequence != handled && matches!(kind, BROWSE | SELECT | NEW | MODIFY) {
            handled = sequence;
            unsafe { handle_project(request, &mut folder, &mut history) };
        } else if sequence != handled && kind != 0 {
            handled = sequence;
            WORKING.store(1, Release);
            let result = match kind {
                _ if !same_media(request) => Err(()),
                PLAY => match folder {
                    Some(name) => unsafe { play_file(wake, request, name, &mut history) },
                    None => Err(()),
                },
                RECORD => unsafe { record_file(wake, request, &mut folder, &mut history) },
                _ => Err(()),
            };
            // This task has lower priority than AudioProcess on single-core
            // MAIN. A block already using the ring finishes before we withdraw it.
            ACTIVE.store(0, Release);
            if kind == PLAY {
                overdub::release();
                for lane in &PLAY_RINGS {
                    lane.store(ptr::null_mut(), Relaxed);
                }
            }
            RING.store(ptr::null_mut(), Relaxed);
            WORKING.store(0, Release);
            if result.is_err() {
                FAILED.store(sequence, Release);
            } else if kind == RECORD && REQUEST.load(Acquire) & KIND != 0 {
                SAVED.store(sequence, Release);
            }
        } else {
            unsafe { wake.take(10) };
        }
    }
}

unsafe fn handle_project(
    request: u32,
    current: &mut Option<Folder>,
    history: &mut Option<History>,
) {
    let command = unsafe { (&raw const PROJECT_COMMAND).read() };
    let result = match command {
        _ if REQUEST.load(Acquire) != request => ProjectReply::Unavailable,
        ProjectCommand::New => ProjectReply::Empty,
        _ if !playable() || unsafe { fs_ready() } == 0 => ProjectReply::Unavailable,
        ProjectCommand::Browse { anchor, reverse } => {
            match unsafe { ProjectPage::load(anchor, reverse) } {
                Ok(page) => ProjectReply::Page(page),
                Err(()) => ProjectReply::Unavailable,
            }
        }
        ProjectCommand::Select(name) => match unsafe { SavedProject::load(name) } {
            Ok(Some(take)) => ProjectReply::Selected(name, take),
            _ => ProjectReply::Unavailable,
        },
        ProjectCommand::Modify(change, folder, generation, controls) => {
            match unsafe { modify_project(request, folder, generation, history, change, controls) }
            {
                Ok(reply) => reply,
                Err(()) => ProjectReply::Unavailable,
            }
        }
    };
    if REQUEST.load(Acquire) == request {
        match result {
            ProjectReply::Empty => {
                *current = None;
                *history = None;
            }
            ProjectReply::Selected(folder, _) => {
                *current = Some(folder);
                *history = None;
            }
            _ => {}
        }
        unsafe { (&raw mut PROJECT_REPLY).write(result) };
    }
    CANCEL_COMMAND.store(0, Release);
    BUSY.store(false, Release);
    // Native menus can reclaim the recorder timer while they are displayed.
    // Deliver the result through the same UI queue used by that timer.
    refresh();
}

unsafe fn modify_project(
    request: u32,
    folder: Folder,
    generation: u32,
    history: &mut Option<History>,
    change: Change,
    controls: Controls,
) -> Result<ProjectReply, ()> {
    let project = unsafe { SavedProject::load(folder)? }.ok_or(())?;
    if project.generation != generation {
        return Err(());
    }
    let mut next = project.next()?;
    controls.apply(&mut next);
    let edit = match change {
        Change::Save => None,
        Change::Clear(mask) => {
            for (index, part) in next.parts.iter_mut().enumerate() {
                if mask & (1 << index) != 0 {
                    part.revision = 0;
                    part.muted = false;
                }
            }
            if next.parts.iter().all(|part| part.revision == 0) {
                next.frames = 0;
            }
            None
        }
        Change::Undo => Some(history.ok_or(())?.toggle(&mut next)),
    };
    unsafe { next.save(folder, request)? };
    match edit {
        Some(edit) => {
            *history = Some(edit);
            Ok(ProjectReply::Edited(next, edit))
        }
        _ => {
            if matches!(change, Change::Clear(_)) {
                *history = None;
            }
            Ok(ProjectReply::Saved(next, change))
        }
    }
}

struct Reader {
    file: Option<File>,
    start: u32,
}

impl Reader {
    unsafe fn open(path: &[u16], expected: u32, format: Format) -> Result<Self, ()> {
        let file = unsafe { File::open_read(path.as_ptr()) }.map_err(|_| ())?;
        let mut reader = Self {
            file: Some(file),
            start: 0,
        };
        let Wave {
            offset,
            frames,
            format: actual,
        } = unsafe { wave::read_header(reader.file.as_mut().unwrap()) }?;
        if expected != frames || actual != format {
            return Err(());
        }
        reader.start = offset;
        Ok(reader)
    }

    unsafe fn read(&mut self, position: u32, samples: &mut [f32]) -> Result<(), ()> {
        let file = self.file.as_mut().unwrap();
        if position == 0 {
            unsafe { file.seek_from_start(self.start as i32) }.map_err(|_| ())?;
        }
        let bytes = unsafe {
            core::slice::from_raw_parts_mut(samples.as_mut_ptr().cast(), samples.len() * 4)
        };
        unsafe { wave::read_exact(file, bytes) }?;
        if samples
            .iter()
            .any(|sample| !sample.is_finite() || sample.abs() > 8.0)
        {
            return Err(());
        }
        Ok(())
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = unsafe { file.close() };
        }
    }
}

unsafe fn play_file(
    wake: &Semaphore,
    request: u32,
    folder: Folder,
    history: &mut Option<History>,
) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 || unsafe { pad_mixer_rate() } != RATE {
        return Err(());
    }
    let mut readers: [Option<Reader>; PART_COUNT] = [const { None }; PART_COUNT];
    let mut project = unsafe { SavedProject::load(folder)? }.ok_or(())?;
    let restore_settings = UI_GENERATION.load(Relaxed) != project.generation;
    if restore_settings {
        *history = None;
    }
    if project.frames == 0 {
        return Err(());
    }
    if !restore_settings {
        unsafe { (&raw const PLAY_CONTROLS).read() }.apply(&mut project);
    }
    let layout = Layout::new(project);
    let midi_parts = layout
        .formats
        .iter()
        .filter(|format| format.is_none())
        .count();
    let clip_slots = workspace::clip_slots(layout.pcm_samples(PART_COUNT), midi_parts)?;
    let mut midi = midi::Playback::new(request, project.frames, clip_slots);
    for (index, part) in project.parts.iter().enumerate() {
        if part.revision == 0 {
            continue;
        }
        let path = part.media(folder, index);
        if part.is_midi() {
            unsafe { midi.load(index, &path, project.frames, part.output) }?;
        } else {
            readers[index] = Some(unsafe { Reader::open(&path, project.frames, part.format()) }?);
        }
    }
    if restore_settings {
        let mut muted = 0;
        for (index, part) in project.parts.iter().enumerate() {
            LEVELS[index].store(u32::from(part.level), Relaxed);
            muted |= u32::from(part.muted) << index;
        }
        MUTED.store(muted, Relaxed);
        MUTE_REQUEST.store(muted, Relaxed);
    }
    unsafe { (&raw mut CREATED_PROJECT).write(project) };
    unsafe { (&raw mut PLAY_LAYOUT).write(layout) };
    let result =
        unsafe { midi.run(|| stream(&mut readers, wake, request, folder, project, history)) };
    ACTIVE.store(0, Release);
    result
}

unsafe fn record_file(
    wake: &Semaphore,
    request: u32,
    current: &mut Option<Folder>,
    history: &mut Option<History>,
) -> Result<(), ()> {
    if !playable() || unsafe { fs_ready() } == 0 || unsafe { pad_mixer_rate() } != RATE {
        return Err(());
    }
    let folder = match *current {
        Some(existing) => existing,
        None => unsafe { project::new_folder(request)? },
    };
    unsafe { project::ensure_directory(folder, request)? };
    let generation = RECORD_GENERATION.load(Relaxed);
    let previous = match unsafe { SavedProject::load(folder)? } {
        Some(project) if project.frames == 0 && project.generation == generation => project,
        Some(_) => return Err(()),
        None if generation != 0 || unsafe { SavedProject::has_manifest(folder)? } => return Err(()),
        None => SavedProject::EMPTY,
    };
    let index = CAPTURE_PART.load(Relaxed) as usize;
    let source = SOURCE.load(Relaxed) as u8;
    let mut project = unsafe { previous.next_media(folder, index, source, request)? };
    unsafe { (&raw const RECORD_CONTROLS).read() }.apply(&mut project);
    if !can_commit(request) {
        return Err(());
    }
    let part = project.parts[index];
    let path = part.media(folder, index);
    project.frames = if part.is_midi() {
        unsafe { write_midi_take(&path, part, wake, request) }?
    } else {
        let mut file = unsafe { File::create(path.as_ptr()) }.map_err(|_| ())?;
        let result = unsafe { write_take(&mut file, part.format(), wake, request) };
        ACTIVE.store(0, Release);
        let close = storage_call(|| unsafe { file.close() }).map_err(|_| ());
        result.and_then(|frames| close.map(|()| frames))?
    };
    unsafe { project.save(folder, request)? };
    *current = Some(folder);
    *history = Some(History::new(
        index,
        previous.parts[index],
        project.parts[index],
    ));
    unsafe { (&raw mut SAVED_FOLDER).write(folder) };
    unsafe { (&raw mut CREATED_PROJECT).write(project) };
    Ok(())
}

unsafe fn write_midi_take(
    path: &[u16],
    part: SavedPart,
    wake: &Semaphore,
    request: u32,
) -> Result<u32, ()> {
    let capture = unsafe { midi::Capture::new(part.input) };
    WRITTEN.store(0, Relaxed);
    ACTIVE.store(request, Release);
    let result = loop {
        let pending = REQUEST.load(Acquire);
        let written = WRITTEN.load(Acquire);
        let finishing =
            pending == (request & !KIND) | FINISH || (pending == request && written == MAX_FRAMES);
        if (pending != request && !finishing) || !playable() || unsafe { fs_ready() } == 0 {
            break Err(());
        }
        if finishing {
            break (written >= MIN_FRAMES).then_some(written).ok_or(());
        }
        unsafe { wake.take(2) };
    };
    ACTIVE.store(0, Release);
    let frames = result?;
    unsafe { capture.save(path, frames, None, request) }?;
    Ok(frames)
}

unsafe fn write_take(
    file: &mut File,
    format: Format,
    wake: &Semaphore,
    request: u32,
) -> Result<u32, ()> {
    // A provisional file has no valid RIFF header and no manifest reference.
    if !can_commit(request) {
        return Err(());
    }
    unsafe { wave::reserve_header(file) }?;
    let ring = workspace::capture().cast::<f32>();
    RING.store(ring, Relaxed);
    READ.store(0, Relaxed);
    WRITTEN.store(0, Relaxed);
    OVERRUN.store(0, Relaxed);
    ACTIVE.store(request, Release);

    let capacity = capture_frames(format);
    let mut read = 0;
    loop {
        let pending = REQUEST.load(Acquire);
        let written = WRITTEN.load(Acquire);
        let finishing =
            pending == (request & !KIND) | FINISH || (pending == request && written == MAX_FRAMES);
        if (pending != request && !finishing)
            || OVERRUN.load(Acquire) != 0
            || !playable()
            || unsafe { fs_ready() } == 0
        {
            return Err(());
        }
        let available = written - read;
        if available == 0 && finishing {
            break;
        }
        if available < LOAD_CHUNK && !finishing {
            unsafe { wake.take(2) };
            continue;
        }
        let slot = read & (capacity - 1);
        let count = available.min(capacity - slot).min(LOAD_CHUNK);
        let samples = unsafe {
            core::slice::from_raw_parts(
                ring.add((slot * format.channels()) as usize).cast::<u8>(),
                (format.bytes_per_frame() * count) as usize,
            )
        };
        if !can_commit(request) {
            return Err(());
        }
        storage_call(|| unsafe { file.write_all(samples) }).map_err(|_| ())?;
        read += count;
        READ.store(read, Release);
    }
    if read < MIN_FRAMES {
        return Err(());
    }
    unsafe { write_header(file, format, read, request)? };
    Ok(read)
}

/// Every configured audio part has a fixed range computed at Play.
/// Empty parts publish their lane only when first used.
#[derive(Clone, Copy)]
struct Layout {
    formats: [Option<Format>; PART_COUNT],
    capacity: u32,
}

impl Layout {
    fn new(project: SavedProject) -> Self {
        let formats = project
            .parts
            .map(|part| (!part.is_midi()).then(|| part.format()));
        // Any stereo part needs the smaller playback rings once we
        // account for all configured parts and the replacement MIDI clip.
        let capacity = if formats.contains(&Some(Format::Stereo)) {
            CAPACITY / 2
        } else {
            CAPACITY
        };
        Self { formats, capacity }
    }

    fn mask(self) -> u32 {
        self.capacity - 1
    }

    fn pcm_samples(self, before: usize) -> usize {
        self.formats[..before]
            .iter()
            .flatten()
            .map(|format| (format.channels() * self.capacity) as usize)
            .sum()
    }
}

#[unsafe(link_section = ".data.looper")]
static mut PLAY_LAYOUT: Layout = Layout {
    formats: [None; PART_COUNT],
    capacity: CAPACITY,
};

unsafe fn ensure_play_lane(index: usize, format: Format) -> Result<(), ()> {
    let layout = unsafe { (&raw const PLAY_LAYOUT).read() };
    if layout.formats[index] != Some(format) {
        return Err(());
    }
    let lane = &PLAY_RINGS[index];
    if lane.load(Relaxed).is_null() {
        let samples = (layout.capacity * format.channels()) as usize;
        let ring = workspace::pcm(layout.pcm_samples(index));
        unsafe { ptr::write_bytes(ring, 0, samples) };
        lane.store(ring, Release);
    }
    Ok(())
}

unsafe fn stream(
    readers: &mut [Option<Reader>; PART_COUNT],
    wake: &Semaphore,
    request: u32,
    folder: Folder,
    mut project: SavedProject,
    history: &mut Option<History>,
) -> Result<(), ()> {
    let length = project.frames;
    let layout = unsafe { (&raw const PLAY_LAYOUT).read() };
    for (index, reader) in readers.iter().enumerate() {
        if reader.is_some() {
            unsafe { ensure_play_lane(index, layout.formats[index].unwrap())? };
        }
    }
    PLAYBACK_MIN_FILL.store(layout.capacity, Relaxed);
    PLAYBACK_UNDERRUNS.store(0, Relaxed);
    MIX_MAX_TICKS.store(0, Relaxed);
    LENGTH.store(length, Relaxed);
    POSITION.store(0, Relaxed);
    READ.store(0, Relaxed);
    WRITTEN.store(0, Relaxed);
    let mut written = 0u32;
    let mut position = 0;
    let mut job = overdub::Job::new();
    while REQUEST.load(Acquire) == request {
        if !playable() || unsafe { fs_ready() } == 0 {
            return Err(());
        }
        let free = layout.capacity - written.wrapping_sub(READ.load(Acquire));
        if free < LOAD_CHUNK {
            ACTIVE.store(request, Release);
            unsafe { job.cycle(folder, &mut project, history, request) };
            unsafe { wake.take(2) };
            continue;
        }
        if position == 0 {
            unsafe { job.switch(folder, &mut project, readers, written)? };
        }
        let slot = written & layout.mask();
        let count = LOAD_CHUNK
            .min(layout.capacity - slot)
            .min(length - position);
        for (index, reader) in readers.iter_mut().enumerate() {
            let ring = PLAY_RINGS[index].load(Relaxed);
            if ring.is_null() {
                continue;
            }
            let channels = layout.formats[index].unwrap().channels();
            let samples = unsafe {
                core::slice::from_raw_parts_mut(
                    ring.add((slot * channels) as usize),
                    (count * channels) as usize,
                )
            };
            match reader {
                Some(input) => storage_call(|| unsafe { input.read(position, samples) })?,
                None => samples.fill(0.0),
            }
        }
        position = (position + count) % length;
        written = written.wrapping_add(count);
        WRITTEN.store(written, Release);
    }
    Ok(())
}
