//! On-card PCM layout and the stock pre-fader channel mapping.
use super::audio::{BLOCK, MAX_FRAMES, MIN_FRAMES, SCALE, can_commit};
use super::{File, dsp_live_input_planes, project::MediaError};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Format {
    Mono,
    Stereo,
}

impl Format {
    pub const fn for_source(source: u8) -> Self {
        if source <= 4 {
            Self::Mono
        } else {
            Self::Stereo
        }
    }

    pub const fn channels(self) -> u32 {
        match self {
            Self::Mono => 1,
            Self::Stereo => 2,
        }
    }

    pub const fn bytes_per_frame(self) -> u32 {
        4 * self.channels()
    }

    fn fields(self) -> [[u8; 4]; 4] {
        let stride = self.bytes_per_frame();
        [
            [3, 0, self.channels() as u8, 0],
            48_000u32.to_le_bytes(),
            (48_000 * stride).to_le_bytes(),
            [stride as u8, 0, 32, 0],
        ]
    }
}

pub(super) struct Wave {
    pub offset: u32,
    pub frames: u32,
    pub format: Format,
}

/// Source numbers are one-based. The first four mixer planes are mono,
/// followed by the left/right planes for inputs 5 through 8.
pub(super) unsafe fn capture_block(source: u8, destination: *mut f32) {
    let format = Format::for_source(source);
    let plane = match format {
        Format::Mono => u32::from(source) - 1,
        Format::Stereo => 4 + (u32::from(source) - 5) * 2,
    };
    let left =
        (dsp_live_input_planes.address() as *const f32).wrapping_add((plane * BLOCK) as usize);
    let channels = format.channels();
    for frame in 0..BLOCK {
        for channel in 0..channels {
            unsafe {
                let sample = left.add((channel * BLOCK + frame) as usize).read();
                destination
                    .add((frame * channels + channel) as usize)
                    .write(sample * (1.0 / SCALE));
            }
        }
    }
}

// Start PCM on a sector boundary. A provisional take stays invalid until
// the worker replaces the zero sector with the final RIFF header.
const SECTOR: usize = 512;
const DATA_HEADER: usize = SECTOR - 8;
const JUNK_BYTES: u32 = (DATA_HEADER - 44) as u32;

// The storage worker owns the area after the capture ring. It only uses
// this sector before capture begins and after the final PCM write returns.
type Header = [[u8; 4]; SECTOR / 4];

fn header_buffer() -> *mut Header {
    super::workspace::write_buffer().cast()
}

pub(super) unsafe fn reserve_header(file: &mut File) -> Result<(), ()> {
    let header = unsafe { &mut *header_buffer() };
    header.fill([0; 4]);
    unsafe { file.write_all(header.as_flattened()) }.map_err(|_| ())
}

pub(super) unsafe fn write_header(
    file: &mut File,
    format: Format,
    frames: u32,
    request: u32,
) -> Result<(), ()> {
    let bytes = frames * format.bytes_per_frame();
    let header = unsafe { &mut *header_buffer() };
    header.fill([0; 4]);
    header[0] = *b"RIFF";
    header[1] = (DATA_HEADER as u32 + bytes).to_le_bytes();
    header[2] = *b"WAVE";
    header[3] = *b"fmt ";
    header[4] = 16u32.to_le_bytes();
    [header[5], header[6], header[7], header[8]] = format.fields();
    header[9] = *b"JUNK";
    header[10] = JUNK_BYTES.to_le_bytes();
    header[DATA_HEADER / 4] = *b"data";
    header[DATA_HEADER / 4 + 1] = bytes.to_le_bytes();
    unsafe { file.seek_from_start(0) }.map_err(|_| ())?;
    if !can_commit(request) {
        return Err(());
    }
    unsafe { file.write_all(header.as_flattened()) }.map_err(|_| ())
}

pub(super) unsafe fn read(file: &mut File, bytes: &mut [u8]) -> Result<usize, MediaError> {
    const END_OF_FILE: i32 = -0x28a7;
    match unsafe { file.read(bytes) } {
        Ok(count) => Ok(count),
        Err(END_OF_FILE) => Ok(0),
        Err(_) => Err(MediaError::Io),
    }
}

pub(super) unsafe fn read_exact(file: &mut File, bytes: &mut [u8]) -> Result<(), MediaError> {
    if unsafe { read(file, bytes)? } == bytes.len() {
        Ok(())
    } else {
        Err(MediaError::Invalid)
    }
}

pub(super) unsafe fn seek_for_read(file: &mut File, offset: u32) -> Result<(), MediaError> {
    // MAIN 1.10 returns this status for a read-only seek beyond the file.
    // The parser bounds offsets to i32::MAX before attempting the seek.
    const SEEK_OUT_OF_RANGE: i32 = -0x28a1;
    match unsafe { file.seek_from_start(offset as i32) } {
        Ok(()) => Ok(()),
        Err(SEEK_OUT_OF_RANGE) => Err(MediaError::Invalid),
        Err(_) => Err(MediaError::Io),
    }
}

pub(super) unsafe fn read_header(file: &mut File) -> Result<Wave, MediaError> {
    let mut riff = [0; 12];
    unsafe { read_exact(file, &mut riff) }?;
    if &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Err(MediaError::Invalid);
    }
    let end = u32::from_le_bytes(riff[4..8].try_into().unwrap())
        .checked_add(8)
        .ok_or(())?;
    let mut offset = 12u32;
    let mut format = None;
    for _ in 0..64 {
        let mut header = [0; 8];
        offset = offset
            .checked_add(8)
            .filter(|offset| *offset <= end)
            .ok_or(())?;
        unsafe { read_exact(file, &mut header) }?;
        let bytes = u32::from_le_bytes(header[4..].try_into().unwrap());
        let next = offset
            .checked_add(bytes)
            .and_then(|end| end.checked_add(bytes & 1))
            .filter(|next| *next <= end && *next <= i32::MAX as u32)
            .ok_or(())?;
        match &header[..4] {
            b"fmt " if bytes >= 16 => {
                let mut field = [0; 16];
                unsafe { read_exact(file, &mut field) }?;
                format = [Format::Mono, Format::Stereo]
                    .into_iter()
                    .find(|format| format.fields().as_flattened() == field);
            }
            b"data" => {
                let format = format.ok_or(())?;
                let stride = format.bytes_per_frame();
                let frames = bytes / stride;
                if bytes % stride != 0 || !(MIN_FRAMES..=MAX_FRAMES).contains(&frames) {
                    return Err(MediaError::Invalid);
                }
                return Ok(Wave {
                    offset,
                    frames,
                    format,
                });
            }
            _ => {}
        }
        unsafe { seek_for_read(file, next)? };
        offset = next;
    }
    Err(MediaError::Invalid)
}
