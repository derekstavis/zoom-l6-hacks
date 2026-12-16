//! Two manifest slots publish each project’s immutable WAV and MIDI revisions.
use super::audio::{MAX_FRAMES, MIN_FRAMES, can_commit};
use super::smf;
use super::wave::{self, Format, Wave, read_exact};
use super::{
    FS_ATTR_DIRECTORY, FS_FIND_NOT_FOUND, File, MIDI_SOURCE, PART_COUNT, Part, Take,
    fs_create_directory, fs_directory_defaults, fs_find_close, fs_find_first, fs_find_next,
    fs_ready, sys_read_clock,
};

const LEGACY_MAGIC: &[u8; 8] = b"L6LOOP01";
const AUDIO_MAGIC: &[u8; 8] = b"L6LOOP02";
const MAGIC: &[u8; 8] = b"L6LOOP03";
const MANIFEST_BODY_LEN: usize = 56;
const MANIFEST_LEN: usize = MANIFEST_BODY_LEN + 4;
pub(super) const MIDI_EVENT_LIMIT: u32 = 1024;
const MAX_GENERATION: u32 = 0x0fff_ffff;
const ROOT: &[u8] = b"A:\\LOOPER";
const ROOT_LEN: usize = ROOT.len();
const NAME_LEN: usize = 24;
const SEARCH_WORDS: usize = 283;
const MAX_ENTRIES: usize = 1024;
pub(super) const PAGE_SIZE: usize = 8;
type Path = [u16; ROOT_LEN + 1 + NAME_LEN + 1 + 13];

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

unsafe fn ensure_root() -> Result<(), ()> {
    let mut root = build_path(b"", b"");
    root[ROOT_LEN] = 0;
    unsafe { ensure_one_directory(root.as_ptr()) }
}

pub(super) unsafe fn ensure_directory(folder: Folder) -> Result<(), ()> {
    unsafe { ensure_root()? };
    unsafe { ensure_one_directory(folder.path(b"").as_ptr()) }
}

unsafe fn ensure_one_directory(path: *const u16) -> Result<(), ()> {
    let mut search = [0u32; SEARCH_WORDS];
    let search = search.as_mut_ptr().cast();
    let result = unsafe { fs_find_first(path, FS_ATTR_DIRECTORY, search) };
    unsafe { fs_find_close(search) };
    let status = if result == FS_FIND_NOT_FOUND {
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
    let mut status = unsafe { fs_find_first(pattern.as_ptr(), FS_ATTR_DIRECTORY, pointer) };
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

pub(super) unsafe fn new_folder() -> Result<Folder, ()> {
    unsafe { ensure_root()? };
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
                }) || SavedProject::load(folder).is_none()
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
        put(&mut bytes[..8], MAGIC);
        put(&mut bytes[8..12], &self.generation.to_le_bytes());
        put(&mut bytes[12..16], &self.frames.to_le_bytes());
        let fields = bytes[16..MANIFEST_BODY_LEN].chunks_exact_mut(10);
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
            unsafe { file.write_all(&bytes) }.map_err(|_| ())
        } else {
            Err(())
        };
        write.and(unsafe { file.close() }.map_err(|_| ()))?;
        can_commit(request).then_some(()).ok_or(())
    }

    unsafe fn load_slot(folder: Folder, slot: u32) -> Option<Self> {
        let mut file = unsafe { File::open_read(Self::manifest(folder, slot).as_ptr()) }.ok()?;
        let mut bytes = [0u8; MANIFEST_LEN];
        let read = unsafe { file.read(&mut bytes) };
        let close = unsafe { file.close() };
        let count = read.ok()?;
        close.ok()?;
        let generation = u32::from_le_bytes(bytes[8..12].try_into().unwrap());
        let frames = u32::from_le_bytes(bytes[12..16].try_into().unwrap());
        if generation == 0
            || generation > MAX_GENERATION
            || generation & 1 != slot
            || (frames != 0 && !(MIN_FRAMES..=MAX_FRAMES).contains(&frames))
        {
            return None;
        }
        let mut project = Self {
            generation,
            frames,
            ..Self::EMPTY
        };
        match (&bytes[..8], count) {
            (magic, 24)
                if magic == LEGACY_MAGIC
                    && matches!(bytes[16], 1 | 2)
                    && bytes[17..20] == [0; 3]
                    && checksum(&bytes[..20]).to_le_bytes() == bytes[20..24] =>
            {
                project.parts[0] = SavedPart {
                    revision: generation,
                    ..SavedPart::empty(bytes[16])
                };
            }
            (magic, 52)
                if magic == AUDIO_MAGIC
                    && checksum(&bytes[..48]).to_le_bytes() == bytes[48..52] =>
            {
                for (part, field) in project.parts.iter_mut().zip(bytes[16..48].chunks_exact(8)) {
                    if field[7] != 0 {
                        return None;
                    }
                    *part = Self::decode_part(field, generation, 8)?;
                }
            }
            (magic, MANIFEST_LEN)
                if magic == MAGIC
                    && checksum(&bytes[..MANIFEST_BODY_LEN]).to_le_bytes()
                        == bytes[MANIFEST_BODY_LEN..] =>
            {
                let fields = bytes[16..MANIFEST_BODY_LEN].chunks_exact(10);
                for (part, field) in project.parts.iter_mut().zip(fields) {
                    if field[9] != 0 {
                        return None;
                    }
                    *part = Self::decode_part(field, generation, MIDI_SOURCE)?;
                    part.input = MidiPort::decode(field[7])?;
                    part.output = MidiPort::decode(field[8])?;
                }
            }
            _ => return None,
        }
        if frames == 0
            && (&bytes[..8] != MAGIC || project.parts.iter().any(|part| part.revision != 0))
        {
            return None;
        }
        Some(project)
    }

    fn decode_part(field: &[u8], generation: u32, max_source: u8) -> Option<SavedPart> {
        let revision = u32::from_le_bytes(field[..4].try_into().unwrap());
        if revision > generation
            || !(1..=max_source).contains(&field[4])
            || field[5] > 10
            || field[6] > 1
        {
            return None;
        }
        Some(SavedPart {
            revision,
            level: field[5],
            muted: field[6] != 0,
            ..SavedPart::empty(field[4])
        })
    }

    unsafe fn validate_midi(self, path: &[u16]) -> Result<(), ()> {
        let mut clip = unsafe { smf::Reader::open(path, self.frames, MIDI_EVENT_LIMIT) }?;
        for _ in 0..=MIDI_EVENT_LIMIT {
            if unsafe { clip.next()? }.is_none() {
                return Ok(());
            }
        }
        Err(())
    }

    unsafe fn validate_media(self, folder: Folder) -> bool {
        self.parts.iter().copied().enumerate().all(|(index, part)| {
            if part.revision == 0 {
                return true;
            }
            let path = part.media(folder, index);
            if part.is_midi() {
                return unsafe { self.validate_midi(&path) }.is_ok();
            }
            let Ok(mut file) = (unsafe { File::open_read(path.as_ptr()) }) else {
                return false;
            };
            let result = (|| {
                let Wave {
                    offset,
                    frames,
                    format,
                } = unsafe { wave::read_header(&mut file) }?;
                if frames != self.frames || format != part.format() {
                    return Err(());
                }
                unsafe {
                    file.seek_from_start((offset + frames * format.bytes_per_frame() - 1) as i32)
                }
                .map_err(|_| ())?;
                unsafe { read_exact(&mut file, &mut [0]) }
            })();
            let close = unsafe { file.close() };
            result.is_ok() && close.is_ok()
        })
    }

    pub unsafe fn has_manifest(folder: Folder) -> bool {
        (0..=1).any(|slot| {
            let Ok(file) = (unsafe { File::open_read(Self::manifest(folder, slot).as_ptr()) })
            else {
                return false;
            };
            let _ = unsafe { file.close() };
            true
        })
    }

    pub unsafe fn load(folder: Folder) -> Option<Self> {
        let mut slots = [unsafe { Self::load_slot(folder, 0) }, unsafe {
            Self::load_slot(folder, 1)
        }];
        if slots[0].map_or(0, |take| take.generation) < slots[1].map_or(0, |take| take.generation) {
            slots.swap(0, 1);
        }
        slots
            .into_iter()
            .flatten()
            .find(|take| unsafe { take.validate_media(folder) })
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
