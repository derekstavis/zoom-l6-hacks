//! Capture one overdub against the playback clock. The mixer masks SD
//! latency with a second ring; only the storage task owns files.
use super::*;

const IDLE: u32 = 0;
const PREPARE: u32 = 1;
const QUEUED: u32 = 2;
const CAPTURING: u32 = 3;
const SAVING: u32 = 4;
const WAIT_BOUNDARY: u32 = 5;
const DONE: u32 = 6;
const ERROR: u32 = 7;
const EDIT: u32 = 8;
const KEEP: u32 = 1;
const CANCEL: u32 = 2;
const OVERRUN: u32 = 3;
const IO_FRAMES: u32 = 512;

counter!(
    DUB_PHASE,
    COMMAND,
    PART,
    INPUT,
    CAPTURED,
    DRAINED,
    SWITCH_FRAME
);
#[unsafe(link_section = ".data.looper")]
static CAPTURE_RING: AtomicPtr<f32> = AtomicPtr::new(ptr::null_mut());

// Both taps run in the same AudioProcess task. The pre-fader tap stages the
// current input block because the return tap uses the post-AINR mix planes.
#[unsafe(link_section = ".data.looper")]
static mut INPUT_BLOCK: [f32; BLOCK as usize * 2] = [0.0; BLOCK as usize * 2];
#[unsafe(link_section = ".data.looper")]
static mut INPUT_READY: bool = false;

#[unsafe(link_section = ".data.looper")]
static mut AUDIBLE_EDIT: Option<(SavedProject, History)> = None;

pub(super) fn undo() {
    if DUB_PHASE.load(Acquire) == IDLE {
        COMMAND.store(0, Relaxed);
        DUB_PHASE.store(EDIT, Release);
    }
}

pub(super) fn queue(index: usize, source: u8) {
    PART.store(index as u32, Relaxed);
    INPUT.store(u32::from(source), Relaxed);
    COMMAND.store(0, Relaxed);
    DUB_PHASE.store(PREPARE, Release);
    unsafe { (&*(&raw const WAKE)).as_ref().unwrap().give() };
}

pub(super) fn toggle() -> bool {
    match DUB_PHASE.load(Acquire) {
        IDLE => false,
        PREPARE | QUEUED => {
            COMMAND.store(CANCEL, Release);
            true
        }
        CAPTURING => {
            COMMAND.store(KEEP, Release);
            true
        }
        _ => true,
    }
}

pub(super) fn update(state: &mut State, now: u32) -> (Transport, bool) {
    match DUB_PHASE.load(Acquire) {
        PREPARE | QUEUED => (Transport::Queued, false),
        CAPTURING => (Transport::Overdub, false),
        SAVING | WAIT_BOUNDARY => {
            let changed = state.status != Status::SavingTake;
            state.show_status(Status::SavingTake, now);
            (Transport::Playing, changed)
        }
        DONE => {
            if let Some((project, edit)) = unsafe { (&raw const AUDIBLE_EDIT).read() } {
                update_edit(state, project, edit, now);
            } else {
                let index = PART.load(Relaxed) as usize;
                state.take.parts[index].passes = state.take.parts[index].passes.saturating_add(1);
                state.undo_part = index;
                state.can_undo = true;
                state.redo = false;
                state.show_status(Status::TakeSaved, now);
            }
            DUB_PHASE.store(IDLE, Release);
            (Transport::Playing, true)
        }
        ERROR => {
            state.show_status(Status::SaveFailed, now);
            DUB_PHASE.store(IDLE, Release);
            (Transport::Playing, true)
        }
        _ => (Transport::Playing, false),
    }
}

pub(super) unsafe fn tap_input() {
    let phase = DUB_PHASE.load(Acquire);
    let active =
        matches!(phase, QUEUED | CAPTURING) && INPUT.load(Relaxed) != u32::from(MIDI_SOURCE);
    unsafe { (&raw mut INPUT_READY).write(active) };
    if !active {
        return;
    }
    let source = INPUT.load(Relaxed) as u8;
    unsafe { wave::capture_block(source, (&raw mut INPUT_BLOCK).cast()) };
}

pub(super) unsafe fn capture_block(position: u32, length: u32) {
    let is_midi = INPUT.load(Relaxed) == u32::from(MIDI_SOURCE);
    let input_ready = is_midi || unsafe { (&raw const INPUT_READY).read() };
    unsafe { (&raw mut INPUT_READY).write(false) };
    let phase = DUB_PHASE.load(Acquire);
    if !matches!(phase, QUEUED | CAPTURING) {
        return;
    }
    let command = COMMAND.load(Acquire);
    if matches!(command, CANCEL | OVERRUN) {
        return;
    }
    if command == KEEP {
        DUB_PHASE.store(SAVING, Release);
        return;
    }
    let first = if phase == CAPTURING || position == 0 {
        0
    } else {
        length - position
    };
    if first >= BLOCK || !input_ready {
        return;
    }
    let written = CAPTURED.load(Relaxed);
    let count = (BLOCK - first).min(length - written);
    if !is_midi && written.wrapping_sub(DRAINED.load(Acquire)) > CAPACITY - count {
        COMMAND.store(OVERRUN, Release);
        return;
    }
    if !is_midi {
        let ring = CAPTURE_RING.load(Relaxed);
        let block = (&raw const INPUT_BLOCK).cast::<f32>();
        let channels = Format::for_source(INPUT.load(Relaxed) as u8).channels();
        for frame in 0..count {
            let from = (first + frame) * channels;
            let to = ((written + frame) & MASK) * channels;
            unsafe {
                ptr::copy_nonoverlapping(
                    block.add(from as usize),
                    ring.add(to as usize),
                    channels as usize,
                );
            }
        }
    }
    CAPTURED.store(written + count, Release);
    DUB_PHASE.store(
        if written + count == length {
            SAVING
        } else {
            CAPTURING
        },
        Release,
    );
}

pub(super) fn midi_capture_frame() -> Option<u32> {
    (DUB_PHASE.load(Acquire) == CAPTURING
        && INPUT.load(Relaxed) == u32::from(MIDI_SOURCE)
        && COMMAND.load(Relaxed) == 0)
        .then(|| CAPTURED.load(Acquire))
}

pub(super) fn audible(read: u32) {
    if DUB_PHASE.load(Acquire) == WAIT_BOUNDARY
        && (read.wrapping_sub(SWITCH_FRAME.load(Relaxed)) as i32) > 0
    {
        DUB_PHASE.store(DONE, Release);
    }
}

unsafe fn free_ring() {
    let ring = CAPTURE_RING.swap(ptr::null_mut(), Relaxed);
    if !ring.is_null() {
        unsafe { vPortFree(ring.cast()) };
    }
}

pub(super) unsafe fn release() {
    DUB_PHASE.store(IDLE, Release);
    unsafe { free_ring() };
}

struct Capture {
    file: Option<File>,
    backing: Option<Reader>,
    next: SavedProject,
    index: usize,
    format: Format,
    scratch: *mut f32,
    read: u32,
}

impl Drop for Capture {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = unsafe { file.close() };
        }
    }
}

struct MidiDub {
    capture: midi::Capture,
    index: usize,
}

pub(super) struct Job {
    capture: Option<Capture>,
    midi: Option<MidiDub>,
    ready: Option<(SavedProject, usize, Option<History>)>,
}

impl Job {
    pub const fn new() -> Self {
        Self {
            capture: None,
            midi: None,
            ready: None,
        }
    }

    pub unsafe fn cycle(
        &mut self,
        folder: Folder,
        project: &mut SavedProject,
        history: &mut Option<History>,
        request: u32,
    ) {
        let phase = DUB_PHASE.load(Acquire);
        let command = COMMAND.load(Acquire);
        if matches!(command, CANCEL | OVERRUN) {
            if matches!(phase, PREPARE | QUEUED | CAPTURING | SAVING) {
                // A cancelled or overrun producer stops at COMMAND before the
                // worker closes its files or returns the allocation.
                self.capture = None;
                self.midi = None;
                unsafe { free_ring() };
                DUB_PHASE.store(if command == OVERRUN { ERROR } else { IDLE }, Release);
            }
            return;
        }
        if phase == EDIT {
            let edit = (|| {
                let mut next = project.next()?;
                let edit = history.ok_or(())?.toggle(&mut next);
                update_controls(&mut next);
                unsafe { next.save(folder, request) }?;
                *history = Some(edit);
                self.ready = Some((next, edit.index, Some(edit)));
                Ok::<(), ()>(())
            })();
            DUB_PHASE.store(if edit.is_ok() { SAVING } else { ERROR }, Release);
            return;
        }
        if phase == PREPARE {
            if INPUT.load(Relaxed) == u32::from(MIDI_SOURCE) {
                let index = PART.load(Relaxed) as usize;
                match unsafe { midi::Capture::new(project.parts[index].input) } {
                    Ok(capture) => {
                        self.midi = Some(MidiDub { capture, index });
                        CAPTURED.store(0, Relaxed);
                        DUB_PHASE.store(QUEUED, Release);
                    }
                    Err(()) => DUB_PHASE.store(ERROR, Release),
                }
            } else {
                let result = unsafe { Capture::open(folder, *project) };
                match result {
                    Ok(capture) => {
                        self.capture = Some(capture);
                        DUB_PHASE.store(QUEUED, Release);
                    }
                    Err(()) => DUB_PHASE.store(ERROR, Release),
                }
            }
            return;
        }
        if phase == SAVING {
            if let Some(capture) = self.midi.take() {
                if REQUEST.load(Acquire) == request {
                    match unsafe { capture.commit(folder, *project, request) } {
                        Ok((next, index)) => {
                            *history =
                                Some(History::new(index, project.parts[index], next.parts[index]));
                            self.ready = Some((next, index, None));
                            return;
                        }
                        Err(()) => (),
                    }
                }
                DUB_PHASE.store(ERROR, Release);
                return;
            }
        }
        let Some(capture) = &mut self.capture else {
            return;
        };
        if phase == QUEUED {
            return;
        }
        let finished = phase == SAVING;
        match unsafe { capture.drain(finished) } {
            Ok(false) => (),
            Ok(true) => {
                let mut capture = self.capture.take().unwrap();
                unsafe { free_ring() };
                if REQUEST.load(Acquire) == request
                    && unsafe { capture.commit(folder, request) }.is_ok()
                {
                    let index = capture.index;
                    *history = Some(History::new(
                        index,
                        project.parts[index],
                        capture.next.parts[index],
                    ));
                    self.ready = Some((capture.next, index, None));
                } else {
                    DUB_PHASE.store(ERROR, Release);
                }
            }
            Err(()) => {
                DUB_PHASE.store(ERROR, Release);
                self.capture = None;
                unsafe { free_ring() };
            }
        }
    }

    pub unsafe fn switch(
        &mut self,
        folder: Folder,
        current: &mut SavedProject,
        readers: &mut [Option<Reader>; PART_COUNT],
        written: u32,
    ) -> Result<(), ()> {
        if let Some((next, index, edit)) = self.ready.take() {
            let part = next.parts[index];
            if part.is_midi() {
                let path = part.media(folder, index);
                let media = (part.revision != 0).then_some(path.as_slice());
                unsafe { midi::switch(index, written, media, next.frames, part.output) }?;
            } else {
                readers[index] = if part.revision != 0 {
                    Some(
                        unsafe {
                            Reader::open(&part.media(folder, index), next.frames, part.format())
                        }?
                        .0,
                    )
                } else {
                    None
                };
            }
            *current = next;
            unsafe { (&raw mut AUDIBLE_EDIT).write(edit.map(|edit| (next, edit))) };
            SWITCH_FRAME.store(written, Relaxed);
            DUB_PHASE.store(WAIT_BOUNDARY, Release);
        }
        Ok(())
    }
}

impl MidiDub {
    unsafe fn commit(
        self,
        folder: Folder,
        project: SavedProject,
        request: u32,
    ) -> Result<(SavedProject, usize), ()> {
        let index = self.index;
        let previous = project.parts[index];
        let mut next = project.next()?;
        let backing = if previous.revision != 0 {
            Some(unsafe {
                smf::Reader::open(
                    &previous.media(folder, index),
                    project.frames,
                    project::MIDI_EVENT_LIMIT,
                )
            }?)
        } else {
            None
        };
        let part = &mut next.parts[index];
        part.revision = next.generation;
        part.source = MIDI_SOURCE;
        unsafe {
            self.capture
                .save(&part.media(folder, index), next.frames, backing)
        }?;
        update_controls(&mut next);
        unsafe { next.save(folder, request) }?;
        Ok((next, index))
    }
}

impl Capture {
    unsafe fn open(folder: Folder, project: SavedProject) -> Result<Self, ()> {
        if project.generation == 0 {
            return Err(());
        }
        let index = PART.load(Relaxed) as usize;
        let part = project.parts[index];
        let backing = if part.revision != 0 {
            Some(
                unsafe { Reader::open(&part.media(folder, index), project.frames, part.format()) }?
                    .0,
            )
        } else {
            None
        };
        let mut next = project.next()?;
        next.parts[index].revision = next.generation;
        next.parts[index].source = INPUT.load(Relaxed) as u8;
        let format = next.parts[index].format();
        if backing.is_some() && part.format() != format {
            return Err(());
        }
        let file = unsafe { File::create(next.parts[index].media(folder, index).as_ptr()) }
            .map_err(|_| ())?;
        let mut capture = Self {
            file: Some(file),
            backing,
            next,
            index,
            format,
            scratch: ptr::null_mut(),
            read: 0,
        };
        unsafe { capture.file.as_mut().unwrap().write_all(&[0; 44]) }.map_err(|_| ())?;
        // Put the SD write buffer behind the capture ring so filesystem
        // calls never share the worker stack with a large PCM buffer.
        let bytes = ((CAPACITY + IO_FRAMES) * format.bytes_per_frame()) as usize;
        let ring = NonNull::new(unsafe { pvPortMalloc(bytes) }.cast::<f32>()).ok_or(())?;
        capture.scratch = ring
            .as_ptr()
            .wrapping_add((CAPACITY * format.channels()) as usize);
        unsafe { ptr::write_bytes(capture.scratch, 0, (IO_FRAMES * format.channels()) as usize) };
        CAPTURE_RING.store(ring.as_ptr(), Relaxed);
        CAPTURED.store(0, Relaxed);
        DRAINED.store(0, Relaxed);
        Ok(capture)
    }

    unsafe fn drain(&mut self, finished: bool) -> Result<bool, ()> {
        let written = CAPTURED.load(Acquire);
        let available = written.saturating_sub(self.read);
        if !finished && available < IO_FRAMES {
            return Ok(false);
        }
        let count = if available != 0 {
            available.min(IO_FRAMES)
        } else {
            (self.next.frames - self.read).min(IO_FRAMES)
        };
        if count == 0 {
            return Ok(true);
        }
        let channels = self.format.channels();
        let samples =
            unsafe { core::slice::from_raw_parts_mut(self.scratch, (count * channels) as usize) };
        match &mut self.backing {
            Some(backing) => unsafe { backing.read(self.read, samples) }?,
            None => samples.fill(0.0),
        }
        let ring = CAPTURE_RING.load(Relaxed);
        for (index, sample) in samples
            .iter_mut()
            .take((available * channels) as usize)
            .enumerate()
        {
            let at =
                ((self.read * channels) as usize + index) & ((CAPACITY * channels) as usize - 1);
            *sample = (*sample + unsafe { ring.add(at).read() }).clamp(-8.0, 8.0);
        }
        let bytes =
            unsafe { core::slice::from_raw_parts(samples.as_ptr().cast(), samples.len() * 4) };
        unsafe { self.file.as_mut().unwrap().write_all(bytes) }.map_err(|_| ())?;
        self.read += count;
        DRAINED.store(self.read.min(written), Release);
        Ok(self.read == self.next.frames)
    }

    unsafe fn commit(&mut self, folder: Folder, request: u32) -> Result<(), ()> {
        let mut file = self.file.take().unwrap();
        let header = unsafe { write_header(&mut file, self.format, self.next.frames) };
        header.and(unsafe { file.close() }.map_err(|_| ()))?;
        update_controls(&mut self.next);
        unsafe { self.next.save(folder, request) }
    }
}

fn update_controls(project: &mut SavedProject) {
    let muted = MUTED.load(Relaxed);
    for (index, part) in project.parts.iter_mut().enumerate() {
        part.level = LEVELS[index].load(Relaxed) as u8;
        part.muted = muted & (1 << index) != 0;
    }
}
