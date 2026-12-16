//! The Looper's format-0 MIDI clips use one tick per 48 kHz audio frame.
use super::{File, wave::read_exact};

const HEADER: &[u8; 18] = b"MThd\0\0\0\x06\0\0\0\x01\x5d\xc0MTrk";
const TEMPO: &[u8; 7] = b"\0\xff\x51\x03\x07\xa1\x20";
const END: &[u8; 3] = b"\xff\x2f\0";
const LENGTH_OFFSET: i32 = HEADER.len() as i32;

#[derive(Clone, Copy)]
pub(super) struct Event {
    pub frame: u32,
    pub bytes: [u8; 3],
}

impl Event {
    pub fn message(self) -> Result<([u8; 3], usize), ()> {
        let length = message_length(self.bytes[0])?;
        if self.bytes[1..length].iter().any(|byte| *byte >= 0x80) {
            return Err(());
        }
        Ok((self.bytes, length))
    }
}

fn message_length(status: u8) -> Result<usize, ()> {
    match status {
        0x80..=0xbf | 0xe0..=0xef => Ok(3),
        0xc0..=0xdf => Ok(2),
        _ => Err(()),
    }
}

fn delta(mut ticks: u32) -> ([u8; 4], usize) {
    let mut bytes = [0; 4];
    let mut at = 3;
    bytes[at] = (ticks & 0x7f) as u8;
    ticks >>= 7;
    while ticks != 0 && at != 0 {
        at -= 1;
        bytes[at] = (ticks & 0x7f) as u8 | 0x80;
        ticks >>= 7;
    }
    (bytes, at)
}

pub(super) struct Writer {
    file: Option<File>,
    position: u32,
    length: u32,
    filled: usize,
    buffer: [u8; 256],
}

impl Writer {
    pub unsafe fn create(path: &[u16]) -> Result<Self, ()> {
        let mut writer = Self {
            file: Some(unsafe { File::create(path.as_ptr()) }.map_err(|_| ())?),
            position: 0,
            length: 0,
            filled: 0,
            buffer: [0; 256],
        };
        let file = writer.file.as_mut().unwrap();
        unsafe {
            file.write_all(HEADER).map_err(|_| ())?;
            file.write_all(&[0; 4]).map_err(|_| ())?;
            writer.add(TEMPO)?;
        }
        Ok(writer)
    }

    pub unsafe fn write(&mut self, event: Event) -> Result<(), ()> {
        let (bytes, size) = event.message()?;
        unsafe { self.advance(event.frame)? };
        unsafe { self.add(&bytes[..size]) }
    }

    pub unsafe fn finish(mut self, frames: u32) -> Result<(), ()> {
        if self.position >= frames {
            return Err(());
        }
        unsafe {
            self.advance(frames)?;
            self.add(END)?;
            self.flush()?;
        }
        let mut file = self.file.take().unwrap();
        let result = unsafe {
            file.seek_from_start(LENGTH_OFFSET)
                .and_then(|()| file.write_all(&self.length.to_be_bytes()))
        };
        result.and(unsafe { file.close() }).map_err(|_| ())
    }

    unsafe fn advance(&mut self, frame: u32) -> Result<(), ()> {
        let ticks = frame
            .checked_sub(self.position)
            .filter(|delta| *delta < (1 << 28))
            .ok_or(())?;
        let (bytes, at) = delta(ticks);
        unsafe { self.add(&bytes[at..])? };
        self.position = frame;
        Ok(())
    }

    unsafe fn add(&mut self, bytes: &[u8]) -> Result<(), ()> {
        if self.filled + bytes.len() > self.buffer.len() {
            unsafe { self.flush()? };
        }
        for (slot, &byte) in self.buffer.iter_mut().skip(self.filled).zip(bytes) {
            *slot = byte;
        }
        self.filled += bytes.len();
        self.length += bytes.len() as u32;
        Ok(())
    }

    unsafe fn flush(&mut self) -> Result<(), ()> {
        unsafe {
            self.file
                .as_mut()
                .unwrap()
                .write_all(&self.buffer[..self.filled])
        }
        .map_err(|_| ())?;
        self.filled = 0;
        Ok(())
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = unsafe { file.close() };
        }
    }
}

pub(super) struct Reader {
    file: Option<File>,
    frames: u32,
    position: u32,
    remaining: u32,
    next: usize,
    end: usize,
    buffer: [u8; 256],
    ended: bool,
}

impl Reader {
    pub unsafe fn open(path: &[u16], frames: u32, max_events: u32) -> Result<Self, ()> {
        let mut reader = Self {
            file: Some(unsafe { File::open_read(path.as_ptr()) }.map_err(|_| ())?),
            frames,
            position: 0,
            remaining: 0,
            next: 0,
            end: 0,
            buffer: [0; 256],
            ended: false,
        };
        let mut header = [0; 29];
        unsafe { read_exact(reader.file.as_mut().unwrap(), &mut header) }?;
        if &header[..18] != HEADER || &header[22..] != TEMPO {
            return Err(());
        }
        let length = u32::from_be_bytes(header[18..22].try_into().unwrap());
        reader.remaining = length.checked_sub(TEMPO.len() as u32).ok_or(())?;
        if reader.remaining > max_events * 7 + 7 {
            return Err(());
        }
        Ok(reader)
    }

    pub unsafe fn next(&mut self) -> Result<Option<Event>, ()> {
        if self.ended {
            return Ok(None);
        }
        let ticks = unsafe { self.delta()? };
        self.position = self.position.checked_add(ticks).ok_or(())?;
        let status = unsafe { self.byte()? };
        if status == 0xff {
            if self.position != self.frames
                || unsafe { self.byte()? } != 0x2f
                || unsafe { self.byte()? } != 0
                || self.remaining != 0
                || self.next != self.end
            {
                return Err(());
            }
            self.ended = true;
            return Ok(None);
        }
        if self.position >= self.frames {
            return Err(());
        }
        let count = message_length(status)?;
        let mut bytes = [status, 0, 0];
        for byte in &mut bytes[1..count] {
            *byte = unsafe { self.byte()? };
            if *byte >= 0x80 {
                return Err(());
            }
        }
        Ok(Some(Event {
            frame: self.position,
            bytes,
        }))
    }

    unsafe fn delta(&mut self) -> Result<u32, ()> {
        let mut ticks = 0;
        for _ in 0..4 {
            let byte = unsafe { self.byte()? };
            ticks = (ticks << 7) | u32::from(byte & 0x7f);
            if byte < 0x80 {
                return Ok(ticks);
            }
        }
        Err(())
    }

    unsafe fn byte(&mut self) -> Result<u8, ()> {
        if self.next == self.end {
            let count = (self.buffer.len() as u32).min(self.remaining) as usize;
            if count == 0 {
                return Err(());
            }
            unsafe { read_exact(self.file.as_mut().unwrap(), &mut self.buffer[..count]) }?;
            self.remaining -= count as u32;
            self.next = 0;
            self.end = count;
        }
        let byte = self.buffer[self.next];
        self.next += 1;
        Ok(byte)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        if let Some(file) = self.file.take() {
            let _ = unsafe { file.close() };
        }
    }
}
