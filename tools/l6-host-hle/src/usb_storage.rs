//! The card reader USB File Transfer exposes: SCSI commands over bulk-only
//! transport, on the SD card image. Its answers are the ones
//! `firmware_api::l6max`'s USB storage facts describe.
use firmware_api::l6max::{
    USB_STORAGE_INQUIRY, USB_STORAGE_SENSE_INVALID_COMMAND, USB_STORAGE_SENSE_MEDIUM_CHANGED,
};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const SECTOR: u64 = 512;
const CBW_LEN: usize = 31;
const CBW_SIGNATURE: &[u8; 4] = b"USBC";
const CSW_SIGNATURE: &[u8; 4] = b"USBS";
const STATUS_PASSED: u8 = 0;
const STATUS_FAILED: u8 = 1;
const STATUS_PHASE_ERROR: u8 = 2;

const TEST_UNIT_READY: u8 = 0x00;
const REQUEST_SENSE: u8 = 0x03;
const INQUIRY: u8 = 0x12;
const READ_CAPACITY: u8 = 0x25;
const READ_10: u8 = 0x28;
const WRITE_10: u8 = 0x2a;

/// A WRITE(10) waiting for its data.
struct Write10 {
    tag: u32,
    offset: u64,
    expected: usize,
    data: Vec<u8>,
}

pub struct Storage {
    card: PathBuf,
    /// The next TEST UNIT READY reports the medium changed.
    attention: bool,
    sense: (u8, u8),
    /// Data and status the host reads next from the IN endpoint.
    input: VecDeque<Vec<u8>>,
    write: Option<Write10>,
}

impl Storage {
    pub fn new(card: &Path) -> Self {
        Self {
            card: card.to_owned(),
            attention: true,
            sense: (0, 0),
            input: VecDeque::new(),
            write: None,
        }
    }

    pub fn card(&self) -> &Path {
        &self.card
    }

    /// Bytes the host sends to the OUT endpoint: a command block, or the
    /// data of the WRITE(10) before it.
    pub fn out(&mut self, data: &[u8]) -> Result<(), i32> {
        if let Some(mut write) = self.write.take() {
            write.data.extend_from_slice(data);
            if write.data.len() < write.expected {
                self.write = Some(write);
                return Ok(());
            }
            let (status, residue) = match self.write_at(write.offset, &write.data[..write.expected])
            {
                Ok(()) => (STATUS_PASSED, 0),
                Err(_) => {
                    self.sense = USB_STORAGE_SENSE_INVALID_COMMAND;
                    (STATUS_FAILED, write.expected as u32)
                }
            };
            self.input.push_back(csw(write.tag, residue, status));
            return Ok(());
        }
        if data.len() != CBW_LEN || &data[..4] != CBW_SIGNATURE {
            return Err(libc::EPIPE);
        }
        let tag = u32::from_le_bytes(data[4..8].try_into().unwrap());
        let length = u32::from_le_bytes(data[8..12].try_into().unwrap());
        let cdb = &data[15..15 + usize::from(data[14].min(16))];
        self.command(tag, length, cdb);
        Ok(())
    }

    /// At most `most` bytes for the IN endpoint, or `None` if nothing waits.
    pub fn input(&mut self, most: usize) -> Option<Vec<u8>> {
        let mut chunk = self.input.pop_front()?;
        if chunk.len() > most {
            let rest = chunk.split_off(most);
            self.input.push_front(rest);
        }
        Some(chunk)
    }

    fn command(&mut self, tag: u32, length: u32, cdb: &[u8]) {
        let opcode = cdb.first().copied().unwrap_or(0xff);
        let field = |range: std::ops::Range<usize>| {
            cdb.get(range).map_or(0, |bytes| {
                bytes
                    .iter()
                    .fold(0u64, |value, byte| value << 8 | u64::from(*byte))
            })
        };
        let reply = match opcode {
            TEST_UNIT_READY if self.attention => {
                self.attention = false;
                Err(USB_STORAGE_SENSE_MEDIUM_CHANGED)
            }
            TEST_UNIT_READY => Ok(Vec::new()),
            REQUEST_SENSE => {
                let (key, code) = std::mem::take(&mut self.sense);
                let mut sense = vec![0; 18];
                sense[0] = 0x70;
                sense[2] = key;
                sense[7] = 10;
                sense[12] = code;
                Ok(sense)
            }
            INQUIRY => Ok(USB_STORAGE_INQUIRY.to_vec()),
            READ_CAPACITY => match self.sectors() {
                Some(sectors) if sectors > 0 => {
                    let mut data = ((sectors - 1).min(u64::from(u32::MAX)) as u32)
                        .to_be_bytes()
                        .to_vec();
                    data.extend_from_slice(&(SECTOR as u32).to_be_bytes());
                    Ok(data)
                }
                _ => Err(USB_STORAGE_SENSE_INVALID_COMMAND),
            },
            READ_10 => self
                .read_at(field(2..6) * SECTOR, field(7..9) * SECTOR)
                .map_err(|_| USB_STORAGE_SENSE_INVALID_COMMAND),
            WRITE_10 => {
                let expected = (field(7..9) * SECTOR) as usize;
                if expected != length as usize {
                    self.input.push_back(csw(tag, length, STATUS_PHASE_ERROR));
                    return;
                }
                if expected > 0 {
                    self.write = Some(Write10 {
                        tag,
                        offset: field(2..6) * SECTOR,
                        expected,
                        data: Vec::with_capacity(expected),
                    });
                    return;
                }
                Ok(Vec::new())
            }
            _ => Err(USB_STORAGE_SENSE_INVALID_COMMAND),
        };
        match reply {
            Ok(mut data) => {
                data.truncate(length as usize);
                let residue = length - data.len() as u32;
                if !data.is_empty() {
                    self.input.push_back(data);
                }
                self.input.push_back(csw(tag, residue, STATUS_PASSED));
            }
            Err(sense) => {
                self.sense = sense;
                self.input.push_back(csw(tag, length, STATUS_FAILED));
            }
        }
    }

    fn sectors(&self) -> Option<u64> {
        std::fs::metadata(&self.card)
            .ok()
            .map(|meta| meta.len() / SECTOR)
    }

    fn read_at(&self, offset: u64, length: u64) -> std::io::Result<Vec<u8>> {
        let mut file = File::open(&self.card)?;
        file.seek(SeekFrom::Start(offset))?;
        let mut data = vec![0; length as usize];
        file.read_exact(&mut data)?;
        Ok(data)
    }

    fn write_at(&self, offset: u64, data: &[u8]) -> std::io::Result<()> {
        let mut file = OpenOptions::new().write(true).open(&self.card)?;
        if offset + data.len() as u64 > file.metadata()?.len() {
            return Err(std::io::Error::other("write past the card's end"));
        }
        file.seek(SeekFrom::Start(offset))?;
        file.write_all(data)
    }
}

fn csw(tag: u32, residue: u32, status: u8) -> Vec<u8> {
    let mut status_block = Vec::with_capacity(13);
    status_block.extend_from_slice(CSW_SIGNATURE);
    status_block.extend_from_slice(&tag.to_le_bytes());
    status_block.extend_from_slice(&residue.to_le_bytes());
    status_block.push(status);
    status_block
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cbw(tag: u32, length: u32, input: bool, cdb: &[u8]) -> Vec<u8> {
        let mut block = vec![0; CBW_LEN];
        block[..4].copy_from_slice(CBW_SIGNATURE);
        block[4..8].copy_from_slice(&tag.to_le_bytes());
        block[8..12].copy_from_slice(&length.to_le_bytes());
        block[12] = if input { 0x80 } else { 0 };
        block[14] = cdb.len() as u8;
        block[15..15 + cdb.len()].copy_from_slice(cdb);
        block
    }

    #[test]
    fn answers_as_the_card_reader_does() {
        let path = std::env::temp_dir().join(format!("l6-hle-usb-storage-{}", std::process::id()));
        std::fs::write(&path, vec![0u8; 4 * SECTOR as usize]).unwrap();
        let mut storage = Storage::new(&path);

        storage.out(&cbw(1, 0, true, &[0, 0, 0, 0, 0, 0])).unwrap();
        assert_eq!(storage.input(64).unwrap()[12], STATUS_FAILED);
        storage
            .out(&cbw(2, 18, true, &[3, 0, 0, 0, 18, 0]))
            .unwrap();
        let sense = storage.input(64).unwrap();
        assert_eq!((sense[2], sense[12]), USB_STORAGE_SENSE_MEDIUM_CHANGED);
        assert_eq!(storage.input(64).unwrap()[12], STATUS_PASSED);
        storage.out(&cbw(3, 0, true, &[0, 0, 0, 0, 0, 0])).unwrap();
        assert_eq!(storage.input(64).unwrap()[12], STATUS_PASSED);

        storage
            .out(&cbw(4, 8, true, &[0x25, 0, 0, 0, 0, 0, 0, 0, 0, 0]))
            .unwrap();
        assert_eq!(storage.input(64).unwrap(), [0, 0, 0, 3, 0, 0, 2, 0]);
        storage.input(64).unwrap();

        let sector: Vec<u8> = (0..SECTOR).map(|n| n as u8).collect();
        storage
            .out(&cbw(5, 512, false, &[0x2a, 0, 0, 0, 0, 3, 0, 0, 1, 0]))
            .unwrap();
        storage.out(&sector[..100]).unwrap();
        assert!(storage.input(64).is_none());
        storage.out(&sector[100..]).unwrap();
        assert_eq!(storage.input(64).unwrap()[12], STATUS_PASSED);
        storage
            .out(&cbw(6, 512, true, &[0x28, 0, 0, 0, 0, 3, 0, 0, 1, 0]))
            .unwrap();
        assert_eq!(storage.input(16384).unwrap(), sector);
        assert_eq!(
            storage.input(64).unwrap()[..8],
            [b'U', b'S', b'B', b'S', 6, 0, 0, 0]
        );

        storage
            .out(&cbw(7, 0, true, &[0x35, 0, 0, 0, 0, 0, 0, 0, 0, 0]))
            .unwrap();
        assert_eq!(storage.input(64).unwrap()[12], STATUS_FAILED);
        std::fs::remove_file(path).unwrap();
    }
}
