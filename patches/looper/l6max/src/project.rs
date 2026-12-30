//! Two manifest slots publish each project’s immutable WAV and MIDI revisions.
use super::audio::{MAX_FRAMES, MIN_FRAMES, can_commit, same_media, storage_call};
use super::smf;
use super::wave::{self, Format, Wave, read_exact};
use super::{
    FS_FIND_NOT_FOUND, FsAttributes, File, MIDI_SOURCE, PART_COUNT, Part, Take,
    fs_create_directory, fs_directory_defaults, fs_find_close, fs_find_first, fs_find_next,
    fs_ready, sys_read_clock,
};

const MAGIC: &[u8; 6] = b"L6LP01";
const HEADER_LEN: usize = MAGIC.len() + 8;
const PART_LEN: usize = 10;
const MANIFEST_BODY_LEN: usize = HEADER_LEN + PART_COUNT * PART_LEN;
const MANIFEST_LEN: usize = MANIFEST_BODY_LEN + 4;
pub(super) const MIDI_EVENT_LIMIT: u32 = 24_576;
const MAX_GENERATION: u32 = 0x0fff_ffff;
const ROOT: &[u8] = b"A:\\LOOPER";
const ROOT_LEN: usize = ROOT.len();
const NAME_LEN: usize = 24;
const SEARCH_WORDS: usize = 283;
const MAX_ENTRIES: usize = 1024;
pub(super) const PAGE_SIZE: usize = 8;
type Path = [u16; ROOT_LEN + 1 + NAME_LEN + 1 + 13];

#[derive(Clone, Copy)]
pub(super) enum MediaError {
    Invalid,
    Io,
}

impl From<()> for MediaError {
    fn from(_: ()) -> Self {
        Self::Invalid
    }
}

impl From<MediaError> for () {
    fn from(_: MediaError) {}
}

unsafe fn exists(path: &[u16]) -> Result<bool, MediaError> {
    match unsafe { open_media(path) } {
        Ok(file) => {
            unsafe { file.close() }.map_err(|_| MediaError::Io)?;
            Ok(true)
        }
        Err(MediaError::Invalid) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) unsafe fn open_media(path: &[u16]) -> Result<File, MediaError> {
    match unsafe { File::open_read(path.as_ptr()) } {
        Ok(file) => Ok(file),
        // On MAIN 1.10, open and directory search share this missing-entry
        // status. Any other open failure leaves the file's existence unknown.
        Err(FS_FIND_NOT_FOUND) => Err(MediaError::Invalid),
        Err(_) => Err(MediaError::Io),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Folder([u8; NAME_LEN]);

impl Folder {
    const EMPTY: Self = Self([0; NAME_LEN]);
    pub const DEMO: Self = {
        let mut result = Self::EMPTY;
        result.0[0] = b'D';
        result.0[1] = b'E';
        result.0[2] = b'M';
        result.0[3] = b'O';
        result
    };

    pub fn name(&self) -> &[u8] {
        let length = self
            .0
            .iter()
            .position(|&byte| byte == 0)
            .unwrap_or(NAME_LEN);
        &self.0[..length]
    }

    fn from_entry(words: &[u32; SEARCH_WORDS]) -> Option<Self> {
        let bytes =
            unsafe { core::slice::from_raw_parts(words.as_ptr().cast::<u8>(), SEARCH_WORDS * 4) };
        let offset = if bytes[0x2c..0x2e] == [0; 2] {
            0x12
        } else {
            0x2c
        };
        let mut folder = Self::EMPTY;
        for (index, pair) in bytes[offset..]
            .chunks_exact(2)
            .take(NAME_LEN + 1)
            .enumerate()
        {
            let [byte, high] = *pair else { return None };
            if byte == 0 && high == 0 {
                return (index > 0 && folder.0[index - 1] != b' ').then_some(folder);
            }
            if index == NAME_LEN
                || high != 0
                || !(byte.is_ascii_alphanumeric() || matches!(byte, b' ' | b'_' | b'-'))
                || (index == 0 && byte == b' ')
            {
                return None;
            }
            folder.0[index] = byte;
        }
        None
    }

    fn stamp(clock: [u16; 6]) -> Option<Self> {
        let [year, month, day, hour, minute, second] = clock;
        if !(2000..2100).contains(&year)
            || !(1..=12).contains(&month)
            || !(1..=31).contains(&day)
            || hour > 23
            || minute > 59
            || second > 59
        {
            return None;
        }
        let mut result = Self::EMPTY;
        result.0[6] = b'_';
        for (offset, value) in [
            (0, year - 2000),
            (2, month),
            (4, day),
            (7, hour),
            (9, minute),
            (11, second),
        ] {
            result.write_pair(offset, value);
        }
        Some(result)
    }

    fn write_pair(&mut self, offset: usize, value: u16) {
        self.0[offset] = b'0' + (value / 10) as u8;
        self.0[offset + 1] = b'0' + (value % 10) as u8;
    }

    fn suffix(&self, stamp: Self) -> Option<u16> {
        match self.name().strip_prefix(stamp.name())? {
            [] => Some(1),
            [b'_', a, b] if a.is_ascii_digit() && b.is_ascii_digit() => {
                Some(u16::from(a - b'0') * 10 + u16::from(b - b'0'))
            }
            _ => None,
        }
    }

    fn numbered(mut value: u16) -> Self {
        let mut folder = Self::EMPTY;
        for (slot, &byte) in folder.0.iter_mut().zip(b"LOOP0000") {
            *slot = byte;
        }
        for digit in folder.0[4..8].iter_mut().rev() {
            *digit = b'0' + (value % 10) as u8;
            value /= 10;
        }
        folder
    }

    fn number(&self) -> Option<u16> {
        let name = self.name();
        let (prefix, digits) = name.split_at_checked(4)?;
        if !prefix.eq_ignore_ascii_case(b"LOOP")
            || digits.len() != 4
            || !digits.iter().all(u8::is_ascii_digit)
        {
            return None;
        }
        Some(
            digits
                .iter()
                .fold(0, |value, digit| value * 10 + u16::from(*digit - b'0')),
        )
    }

    pub fn path(self, file: &[u8]) -> Path {
        build_path(self.name(), file)
    }
}

fn build_path(folder: &[u8], file: &[u8]) -> Path {
    let mut result = [0; ROOT_LEN + 1 + NAME_LEN + 1 + 13];
    let root = ROOT.iter().copied();
    let separator = core::iter::once(b'\\');
    let tail = (!file.is_empty()).then(|| b'\\').into_iter();
    for (dst, byte) in result.iter_mut().zip(
        root.chain(separator)
            .chain(folder.iter().copied())
            .chain(tail)
            .chain(file.iter().copied()),
    ) {
        *dst = u16::from(byte);
    }
    result
}

unsafe fn ensure_root(request: u32) -> Result<(), ()> {
    let mut root = build_path(b"", b"");
    root[ROOT_LEN] = 0;
    unsafe { ensure_one_directory(root.as_ptr(), request) }
}

pub(super) unsafe fn ensure_directory(folder: Folder, request: u32) -> Result<(), ()> {
    unsafe { ensure_root(request)? };
    unsafe { ensure_one_directory(folder.path(b"").as_ptr(), request) }
}

unsafe fn ensure_one_directory(path: *const u16, request: u32) -> Result<(), ()> {
    let mut search = [0u32; SEARCH_WORDS];
    let search = search.as_mut_ptr().cast();
    let result = unsafe { fs_find_first(path, FsAttributes::DIRECTORY, search) };
    unsafe { fs_find_close(search) };
    let status = if result == FS_FIND_NOT_FOUND {
        if !can_commit(request) {
            return Err(());
        }
        unsafe { fs_create_directory(path, fs_directory_defaults(), 0) }
    } else {
        result
    };
    if status == 0 { Ok(()) } else { Err(()) }
}

unsafe fn scan(mut visit: impl FnMut(Folder) -> Result<(), ()>) -> Result<(), ()> {
    let pattern = build_path(b"*", b"");
    let mut search = [0u32; SEARCH_WORDS];
    let pointer = search.as_mut_ptr().cast();
    let mut status = unsafe { fs_find_first(pattern.as_ptr(), FsAttributes::DIRECTORY, pointer) };
    let result = (|| {
        for _ in 0..MAX_ENTRIES {
            if status == FS_FIND_NOT_FOUND {
                return Ok(());
            }
            if status != 0 || unsafe { fs_ready() } == 0 {
                return Err(());
            }
            if let Some(folder) = Folder::from_entry(&search) {
                visit(folder)?;
            }
            status = unsafe { fs_find_next(pointer) };
        }
        Err(())
    })();
    unsafe { fs_find_close(pointer) };
    result
}

pub(super) unsafe fn new_folder(request: u32) -> Result<Folder, ()> {
    unsafe { ensure_root(request)? };
    let mut date = [0; 6];
    unsafe { sys_read_clock(date.as_mut_ptr()) };
    let timestamp = Folder::stamp(date);
    let mut highest = 0;
    let mut collision = 0;
    unsafe {
        scan(|folder| {
            if let Some(number) = folder.number() {
                highest = highest.max(number);
            }
            if let Some(number) = timestamp.and_then(|stamp| folder.suffix(stamp)) {
                collision = collision.max(number);
            }
            Ok(())
        })?
    };
    if let Some(mut stamp) = timestamp.filter(|_| collision < 99) {
        if collision != 0 {
            stamp.0[13] = b'_';
            stamp.write_pair(14, collision + 1);
        }
        return Ok(stamp);
    }
    if highest == 9999 {
        return Err(());
    }
    Ok(Folder::numbered(highest + 1))
}

#[derive(Clone, Copy)]
pub(super) struct ProjectPage {
    pub names: [Folder; PAGE_SIZE],
    pub len: usize,
    pub more: bool,
}

impl ProjectPage {
    pub const EMPTY: Self = Self {
        names: [Folder::EMPTY; PAGE_SIZE],
        len: 0,
        more: false,
    };

    pub unsafe fn load(anchor: Option<Folder>, reverse: bool) -> Result<Self, ()> {
        let mut page = Self::EMPTY;
        unsafe {
            scan(|folder| {
                if anchor.is_some_and(|boundary| {
                    if reverse {
                        folder >= boundary
                    } else {
                        folder <= boundary
                    }
                }) || !SavedProject::has_header(folder)?
                {
                    return Ok(());
                }
                let index = page.names[..page.len]
                    .iter()
                    .position(|current| {
                        if reverse {
                            folder > *current
                        } else {
                            folder < *current
                        }
                    })
                    .unwrap_or(page.len);
                if page.len == PAGE_SIZE {
                    page.more = true;
                }
                if index < PAGE_SIZE {
                    page.len = (page.len + 1).min(PAGE_SIZE);
                    for row in ((index + 1)..page.len).rev() {
                        page.names[row] = page.names[row - 1];
                    }
                    page.names[index] = folder;
                }
                Ok(())
            })?
        };
        if reverse {
            page.names[..page.len].reverse();
        }
        Ok(page)
    }
}

/// Low four bits hold the zero-based MIDI channel. Bit four means USB.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct MidiPort(u8);

impl MidiPort {
    pub const DEFAULT: Self = Self(0);

    pub fn new(usb: bool, channel: u8) -> Self {
        Self((u8::from(usb) << 4) | (channel - 1))
    }

    fn decode(value: u8) -> Option<Self> {
        (value < 32).then_some(Self(value))
    }

    pub fn usb(self) -> bool {
        self.0 & 16 != 0
    }

    pub fn channel(self) -> u8 {
        self.0 & 15
    }
}

#[derive(Clone, Copy)]
pub(super) struct SavedPart {
    pub revision: u32,
    pub source: u8,
    pub level: u8,
    pub muted: bool,
    pub input: MidiPort,
    pub output: MidiPort,
}

impl SavedPart {
    pub fn format(self) -> Format {
        Format::for_source(self.source)
    }

    const fn empty(source: u8) -> Self {
        Self {
            revision: 0,
            source,
            level: 10,
            muted: false,
            input: MidiPort::DEFAULT,
            output: MidiPort::DEFAULT,
        }
    }

    pub fn is_midi(self) -> bool {
        self.source == MIDI_SOURCE
    }

    pub fn media(self, folder: Folder, index: usize) -> Path {
        let mut name = if self.is_midi() {
            *b"A0000000.MID"
        } else {
            *b"A0000000.WAV"
        };
        name[0] += index as u8;
        let mut revision = self.revision;
        for digit in name[1..8].iter_mut().rev() {
            *digit = b"0123456789ABCDEF"[(revision & 15) as usize];
            revision >>= 4;
        }
        folder.path(&name)
    }
}

#[derive(Clone, Copy)]
pub(super) struct SavedProject {
    pub generation: u32,
    pub frames: u32,
    pub parts: [SavedPart; PART_COUNT],
}

impl SavedProject {
    pub const EMPTY: Self = Self {
        generation: 0,
        frames: 0,
        parts: [
            SavedPart::empty(1),
            SavedPart::empty(2),
            SavedPart::empty(3),
            SavedPart::empty(4),
        ],
    };

    pub fn next(mut self) -> Result<Self, ()> {
        if self.generation >= MAX_GENERATION {
            return Err(());
        }
        self.generation += 1;
        Ok(self)
    }

    pub unsafe fn next_media(
        self,
        folder: Folder,
        index: usize,
        source: u8,
        request: u32,
    ) -> Result<Self, ()> {
        let mut next = self.next()?;
        for _ in 0..MAX_ENTRIES {
            next.parts[index].source = source;
            next.parts[index].revision = next.generation;
            let path = next.parts[index].media(folder, index);
            if !can_commit(request) {
                return Err(());
            }
            if !unsafe { exists(&path)? } {
                return Ok(next);
            }
            // Stay in the slot opposite the valid manifest while skipping
            // filenames left by interrupted or structurally invalid takes.
            next = next.next()?.next()?;
        }
        Err(())
    }

    pub fn take(self) -> Take {
        let mut take = Take::new();
        take.length = self.frames.div_ceil(48);
        for (index, media) in self.parts.iter().enumerate() {
            let part = &mut take.parts[index];
            *part = Part::new(media.source);
            part.passes = u8::from(media.revision != 0);
            part.level = media.level;
            part.muted = media.muted;
            part.input_usb = media.input.usb();
            part.input_channel = media.input.channel() + 1;
            part.output_usb = media.output.usb();
            part.output_channel = media.output.channel() + 1;
        }
        take
    }

    fn manifest(folder: Folder, generation: u32) -> Path {
        let mut name = *b"LOOP0.L6P";
        name[4] += (generation & 1) as u8;
        folder.path(&name)
    }

    pub unsafe fn save(self, folder: Folder, request: u32) -> Result<(), ()> {
        let mut bytes = [0u8; MANIFEST_LEN];
        put(&mut bytes[..MAGIC.len()], MAGIC);
        put(&mut bytes[6..10], &self.generation.to_le_bytes());
        put(&mut bytes[10..14], &self.frames.to_le_bytes());
        let fields = bytes[HEADER_LEN..MANIFEST_BODY_LEN].chunks_exact_mut(PART_LEN);
        for (part, field) in self.parts.iter().zip(fields) {
            put(&mut field[..4], &part.revision.to_le_bytes());
            field[4] = part.source;
            field[5] = part.level;
            field[6] = u8::from(part.muted);
            field[7] = part.input.0;
            field[8] = part.output.0;
        }
        let crc = checksum(&bytes[..MANIFEST_BODY_LEN]).to_le_bytes();
        put(&mut bytes[MANIFEST_BODY_LEN..], &crc);
        if !can_commit(request) {
            return Err(());
        }
        let mut file = unsafe { File::create(Self::manifest(folder, self.generation).as_ptr()) }
            .map_err(|_| ())?;
        let write = if can_commit(request) {
            storage_call(|| unsafe { file.write_all(&bytes) }).map_err(|_| ())
        } else {
            Err(())
        };
        write.and(storage_call(|| unsafe { file.close() }).map_err(|_| ()))?;
        same_media(request).then_some(()).ok_or(())
    }

    unsafe fn load_slot(folder: Folder, slot: u32) -> Result<Option<Self>, MediaError> {
        let mut file = match unsafe { open_media(&Self::manifest(folder, slot)) } {
            Ok(file) => file,
            Err(MediaError::Invalid) => return Ok(None),
            Err(error) => return Err(error),
        };
        let mut bytes = [0u8; MANIFEST_LEN + 1];
        let read = unsafe { wave::read(&mut file, &mut bytes) };
        let close = unsafe { file.close() };
        let count = read?;
        close.map_err(|_| MediaError::Io)?;
        if count != MANIFEST_LEN
            || &bytes[..MAGIC.len()] != MAGIC
            || checksum(&bytes[..MANIFEST_BODY_LEN]).to_le_bytes()
                != bytes[MANIFEST_BODY_LEN..MANIFEST_LEN]
        {
            return Ok(None);
        }
        let generation = u32::from_le_bytes(bytes[6..10].try_into().unwrap());
        let frames = u32::from_le_bytes(bytes[10..14].try_into().unwrap());
        if generation == 0
            || generation > MAX_GENERATION
            || generation & 1 != slot
            || (frames != 0 && !(MIN_FRAMES..=MAX_FRAMES).contains(&frames))
        {
            return Ok(None);
        }
        let mut project = Self {
            generation,
            frames,
            ..Self::EMPTY
        };
        let fields = bytes[HEADER_LEN..MANIFEST_BODY_LEN].chunks_exact(PART_LEN);
        for (part, field) in project.parts.iter_mut().zip(fields) {
            let Some(decoded) = Self::decode_part(field, generation) else {
                return Ok(None);
            };
            *part = decoded;
        }
        if frames == 0 && project.parts.iter().any(|part| part.revision != 0) {
            return Ok(None);
        }
        Ok(Some(project))
    }

    fn decode_part(field: &[u8], generation: u32) -> Option<SavedPart> {
        let revision = u32::from_le_bytes(field[..4].try_into().unwrap());
        if revision > generation
            || !(1..=MIDI_SOURCE).contains(&field[4])
            || field[5] > 10
            || field[6] > 1
            || field[9] != 0
        {
            return None;
        }
        Some(SavedPart {
            revision,
            level: field[5],
            muted: field[6] != 0,
            source: field[4],
            input: MidiPort::decode(field[7])?,
            output: MidiPort::decode(field[8])?,
        })
    }

    unsafe fn validate_midi(self, path: &[u16]) -> Result<(), MediaError> {
        let mut clip = unsafe { smf::Reader::open(path, self.frames, MIDI_EVENT_LIMIT) }?;
        let result = (|| {
            for _ in 0..=MIDI_EVENT_LIMIT {
                if unsafe { clip.next()? }.is_none() {
                    return Ok(());
                }
            }
            Err(MediaError::Invalid)
        })();
        unsafe { clip.close()? };
        result
    }

    unsafe fn validate_media(self, folder: Folder) -> Result<(), MediaError> {
        for (index, part) in self.parts.iter().copied().enumerate() {
            if part.revision == 0 {
                continue;
            }
            let path = part.media(folder, index);
            if part.is_midi() {
                unsafe { self.validate_midi(&path)? };
                continue;
            }
            let mut file = unsafe { open_media(&path) }?;
            let result = (|| {
                let Wave {
                    offset,
                    frames,
                    format,
                } = unsafe { wave::read_header(&mut file) }?;
                if frames != self.frames || format != part.format() {
                    return Err(MediaError::Invalid);
                }
                let last = offset + frames * format.bytes_per_frame() - 1;
                unsafe {
                    wave::seek_for_read(&mut file, last)?;
                    read_exact(&mut file, &mut [0])
                }
            })();
            unsafe { file.close() }.map_err(|_| MediaError::Io)?;
            result?;
        }
        Ok(())
    }

    pub unsafe fn has_manifest(folder: Folder) -> Result<bool, MediaError> {
        Ok(unsafe { exists(&Self::manifest(folder, 0))? || exists(&Self::manifest(folder, 1))? })
    }

    unsafe fn has_header(folder: Folder) -> Result<bool, MediaError> {
        Ok(unsafe {
            Self::load_slot(folder, 0)?.is_some() || Self::load_slot(folder, 1)?.is_some()
        })
    }

    pub unsafe fn load(folder: Folder) -> Result<Option<Self>, MediaError> {
        let mut slots = [unsafe { Self::load_slot(folder, 0)? }, unsafe {
            Self::load_slot(folder, 1)?
        }];
        if slots[0].map_or(0, |take| take.generation) < slots[1].map_or(0, |take| take.generation) {
            slots.swap(0, 1);
        }
        for project in slots.into_iter().flatten() {
            match unsafe { project.validate_media(folder) } {
                Ok(()) => return Ok(Some(project)),
                Err(MediaError::Invalid) => (),
                Err(error) => return Err(error),
            }
        }
        Ok(None)
    }
}

fn put(destination: &mut [u8], source: &[u8]) {
    for (byte, value) in destination.iter_mut().zip(source) {
        *byte = *value;
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320 & 0u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}
