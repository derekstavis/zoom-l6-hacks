//! The SD card filesystem, as payloads reach it through the firmware's FatFs
//! wrappers. The card is held in memory: inserting one copies its files, and
//! each file a payload writes is handed back on close, for the device to
//! store on the card image.

use super::{Call, Service};
use crate::Error;
use std::collections::BTreeMap;
use std::path::Path;

/// `fs_find_first` and `fs_find_next` when nothing (more) matches.
const FIND_NOT_FOUND: i32 = -0x28a6;
/// `fs_seek` past the end of a file opened only to read, as the looper
/// depends on.
const SEEK_OUT_OF_RANGE: i32 = -0x28a1;
/// A failing call whose device status the HLE has not observed. Callers in
/// this repository test only for zero.
const FAILED: i32 = -1;
/// `FS_SEEK_SET`: the firmware's start origin.
const SEEK_SET: u32 = firmware_api::l6max::FsWhence::SET.0;
/// `FS_OPEN_CREATE_READ_WRITE`: create or replace, then read and write.
const OPEN_CREATE: u32 = firmware_api::l6max::FsOpenFlags::CREATE_READ_WRITE.0;
/// Search-record fields both payload readers use: the 8.3 name at 0x12 and,
/// when the name is not 8.3, the long name at 0x2c, as UTF-16.
const SHORT_NAME: u32 = 0x12;
const LONG_NAME: u32 = 0x2c;
const LONG_NAME_UNITS: usize = 256;
const ATTRIBUTE_DIRECTORY: u32 = 0x10;
const ATTRIBUTE_ARCHIVE: u32 = 0x20;

/// One card's contents, by path below `A:\` with `\` separators.
#[derive(Clone, Debug, Default)]
pub struct Card {
    files: BTreeMap<String, Vec<u8>>,
    directories: Vec<String>,
}

impl Card {
    /// Copy every file under `root`.
    pub fn from_directory(root: &Path) -> Result<Self, Error> {
        let mut card = Self::default();
        let mut pending = vec![(root.to_path_buf(), String::new())];
        while let Some((directory, prefix)) = pending.pop() {
            let entries = std::fs::read_dir(&directory)
                .map_err(|error| Error::Image(format!("{}: {error}", directory.display())))?;
            for entry in entries {
                let entry = entry.map_err(|error| Error::Image(error.to_string()))?;
                let name = entry.file_name().to_string_lossy().into_owned();
                let path = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}\\{name}")
                };
                if entry.path().is_dir() {
                    card.directories.push(path.clone());
                    pending.push((entry.path(), path));
                } else {
                    let bytes = std::fs::read(entry.path()).map_err(|error| {
                        Error::Image(format!("{}: {error}", entry.path().display()))
                    })?;
                    card.files.insert(path, bytes);
                }
            }
        }
        Ok(card)
    }

    /// Copy every file on a FAT card image.
    pub fn from_image(image: &Path) -> Result<Self, Error> {
        let fail = |error: std::io::Error| Error::Image(format!("{}: {error}", image.display()));
        let mut volume = sd_image::open(image).map_err(fail)?;
        let mut card = Self::default();
        let mut pending = vec![String::new()];
        while let Some(directory) = pending.pop() {
            for entry in volume
                .entries(&directory.replace('\\', "/"))
                .map_err(fail)?
            {
                if entry.name == "." || entry.name == ".." {
                    continue;
                }
                let path = if directory.is_empty() {
                    entry.name.clone()
                } else {
                    format!("{directory}\\{}", entry.name)
                };
                if entry.directory {
                    card.directories.push(path.clone());
                    pending.push(path);
                } else {
                    let bytes = volume.read(&path.replace('\\', "/")).map_err(fail)?;
                    card.files.insert(path, bytes);
                }
            }
        }
        Ok(card)
    }

    /// Every file, by its path with `\` separators.
    pub fn files(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.files
            .iter()
            .map(|(path, bytes)| (path.as_str(), bytes.as_slice()))
    }

    pub fn file(&self, path: &str) -> Option<&[u8]> {
        let key = self.key(path)?;
        self.files.get(&key).map(Vec::as_slice)
    }

    /// The names of the WAVs directly in `directory` (`\\`-separated), in
    /// name order.
    pub fn wavs_in(&self, directory: &str) -> Vec<String> {
        let prefix = format!("{}\\", directory.to_ascii_uppercase());
        self.files
            .keys()
            .filter_map(|path| {
                let name = path.to_ascii_uppercase().strip_prefix(&prefix)?.to_owned();
                (!name.contains('\\') && name.ends_with(".WAV"))
                    .then(|| path[prefix.len()..].to_owned())
            })
            .collect()
    }

    /// Record a directory made outside the payloads, such as a take folder.
    pub fn add_directory(&mut self, path: &str) {
        if !self.has_directory(path) {
            self.directories.push(path.to_owned());
        }
    }

    fn has_directory(&self, path: &str) -> bool {
        path.is_empty()
            || self
                .directories
                .iter()
                .any(|directory| directory.eq_ignore_ascii_case(path))
    }

    /// Create or empty `path`, if its directory exists; its stored spelling.
    fn create(&mut self, path: &str) -> Option<String> {
        if let Some(key) = self.key(path) {
            self.files.insert(key.clone(), Vec::new());
            return Some(key);
        }
        let parent = path.rsplit_once('\\').map_or("", |(parent, _)| parent);
        if !self.has_directory(parent) {
            return None;
        }
        self.files.insert(path.to_owned(), Vec::new());
        Some(path.to_owned())
    }

    /// The stored spelling of `path`, matched without case as FAT does.
    fn key(&self, path: &str) -> Option<String> {
        self.files
            .keys()
            .find(|key| key.eq_ignore_ascii_case(path))
            .cloned()
    }

    /// Entries directly inside `directory` whose names match `pattern`.
    fn entries(&self, directory: &str, pattern: &str) -> Vec<(String, bool)> {
        let inside = |path: &str| {
            let (parent, name) = path.rsplit_once('\\').unwrap_or(("", path));
            (parent.eq_ignore_ascii_case(directory) && matches(pattern, name))
                .then(|| name.to_owned())
        };
        let mut entries = self
            .directories
            .iter()
            .filter_map(|path| inside(path).map(|name| (name, true)))
            .chain(
                self.files
                    .keys()
                    .filter_map(|path| inside(path).map(|name| (name, false))),
            )
            .collect::<Vec<_>>();
        entries.sort();
        entries
    }
}

/// Open files and searches.
#[derive(Debug, Default)]
pub struct Files {
    pub card: Option<Card>,
    open: BTreeMap<u32, (String, usize)>,
    /// Open files that were written.
    dirty: std::collections::BTreeSet<u32>,
    /// Open files opened only to read.
    read_only: std::collections::BTreeSet<u32>,
    /// Directories made, then files written and closed, since the device
    /// last stored them: a directory has no bytes.
    written: Vec<(String, Option<Vec<u8>>)>,
    searches: BTreeMap<u32, Vec<(String, bool)>>,
    next_handle: u32,
}

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "fs_mount" => mount,
        "fs_ready" => ready,
        "fs_find_first" => find_first,
        "fs_find_next" => find_next,
        "fs_find_close" => find_close,
        "fs_open" => open,
        "fs_read" => read,
        "fs_write" => write,
        "fs_directory_defaults" => directory_defaults,
        "fs_create_directory" => create_directory,
        "fs_seek" => seek,
        "fs_close" => close,
        _ => return None,
    })
}

fn status(value: i32) -> Result<Option<u32>, Error> {
    Ok(Some(value as u32))
}

/// A NUL-terminated UTF-16 path, `A:\` stripped.
fn path(call: &mut Call, address: u32) -> Result<String, Error> {
    let mut text = String::new();
    for index in 0..1024 {
        let unit = call.guest().u16(address + 2 * index)?;
        if unit == 0 {
            break;
        }
        text.push(char::from_u32(u32::from(unit)).unwrap_or('?'));
    }
    let stripped = text
        .strip_prefix("A:\\")
        .or_else(|| text.strip_prefix("A:"))
        .unwrap_or(&text);
    Ok(stripped.trim_end_matches('\\').to_owned())
}

/// FAT wildcard match: `*` any run, `?` one character, without case.
fn matches(pattern: &str, name: &str) -> bool {
    fn go(pattern: &[u8], name: &[u8]) -> bool {
        match (pattern.first(), name.first()) {
            (None, None) => true,
            (Some(b'*'), _) => {
                go(&pattern[1..], name) || (!name.is_empty() && go(pattern, &name[1..]))
            }
            (Some(b'?'), Some(_)) => go(&pattern[1..], &name[1..]),
            (Some(p), Some(n)) if p.eq_ignore_ascii_case(n) => go(&pattern[1..], &name[1..]),
            _ => false,
        }
    }
    go(pattern.as_bytes(), name.as_bytes())
}

fn is_short_name(name: &str) -> bool {
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let valid = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b"_-~".contains(&b))
    };
    (1..=8).contains(&stem.len()) && extension.len() <= 3 && valid(stem) && valid(extension)
}

fn write_name(call: &mut Call, info: u32, offset: u32, name: &str) -> Result<(), Error> {
    for (index, unit) in name
        .encode_utf16()
        .chain([0])
        .take(LONG_NAME_UNITS)
        .enumerate()
    {
        call.guest()
            .write(info + offset + 2 * index as u32, &unit.to_le_bytes())?;
    }
    Ok(())
}

/// Fill a search record with the next pending entry.
fn next_entry(call: &mut Call, info: u32) -> Result<Option<u32>, Error> {
    let Some(entry) = call
        .state()
        .files
        .searches
        .get_mut(&info)
        .and_then(|entries| (!entries.is_empty()).then(|| entries.remove(0)))
    else {
        return status(FIND_NOT_FOUND);
    };
    let (name, _) = entry;
    call.guest().fill(
        info + SHORT_NAME,
        LONG_NAME_UNITS * 2 + (LONG_NAME - SHORT_NAME) as usize,
        0,
    )?;
    if is_short_name(&name) {
        write_name(call, info, SHORT_NAME, &name)?;
    } else {
        write_name(call, info, LONG_NAME, &name)?;
    }
    status(0)
}

/// `fs_ready()`: nonzero while a card is mounted.
/// `fs_mount(drive)`: 0 once drive A's card is mounted, as startup and the
/// card-insertion handler mount it.
fn mount(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    if args[0] != u32::from(b'A') || call.state().files.card.is_none() {
        return status(FAILED);
    }
    status(0)
}

fn ready(call: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(u32::from(call.state().files.card.is_some())))
}

/// `fs_find_first(pattern, attributes, info)`.
fn find_first(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (pattern, attributes, info) = (path(call, args[0])?, args[1], args[2]);
    let Some(card) = &call.state().files.card else {
        return status(FAILED);
    };
    let (directory, name) = pattern.rsplit_once('\\').unwrap_or(("", &pattern));
    let entries = card
        .entries(directory, name)
        .into_iter()
        .filter(|(_, directory)| {
            if *directory {
                attributes & ATTRIBUTE_DIRECTORY != 0
            } else {
                attributes & ATTRIBUTE_ARCHIVE != 0
            }
        })
        .collect();
    call.state().files.searches.insert(info, entries);
    next_entry(call, info)
}

fn find_next(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    next_entry(call, args[0])
}

fn find_close(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    call.state().files.searches.remove(&args[0]);
    status(0)
}

/// `fs_open(handle, path, flags, mode)`: open to read, or create to write.
fn open(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (handle, flags) = (args[0], args[2]);
    if flags != 0 && flags != OPEN_CREATE {
        return Err(Error::Unsupported {
            service: format!("fs_open with flags {flags:#x}"),
            payload: call.payload.to_owned(),
        });
    }
    let path = path(call, args[1])?;
    let files = &mut call.state().files;
    let key = match files.card.as_mut() {
        Some(card) if flags == OPEN_CREATE => card.create(&path),
        Some(card) => card.key(&path),
        None => None,
    };
    let Some(key) = key else {
        // MAIN 1.10 reports a missing file as a search finds none.
        return status(if flags == 0 { FIND_NOT_FOUND } else { FAILED });
    };
    files.next_handle += 1;
    let id = files.next_handle;
    files.open.insert(id, (key, 0));
    if flags == 0 {
        files.read_only.insert(id);
    }
    call.guest().set_u32(handle, id)?;
    status(0)
}

/// `fs_read(handle, data, length, actual)`. At the end of the file the
/// firmware reports an error status with no bytes read.
fn read(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (handle, data, length, actual) = (args[0], args[1], args[2] as usize, args[3]);
    let files = &mut call.state().files;
    let (Some((key, position)), Some(card)) = (files.open.get_mut(&handle), files.card.as_ref())
    else {
        return status(FAILED);
    };
    let bytes = &card.files[key.as_str()];
    let start = (*position).min(bytes.len());
    let chunk = bytes[start..(start + length).min(bytes.len())].to_vec();
    *position = start + chunk.len();
    call.guest().write(data, &chunk)?;
    call.guest().set_u32(actual, chunk.len() as u32)?;
    status(if chunk.is_empty() && length != 0 {
        FAILED
    } else {
        0
    })
}

/// `fs_directory_defaults()`: the options the recorder passes when it makes
/// a folder. Only `fs_create_directory` reads them, and the HLE's ignores
/// them.
fn directory_defaults(_: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(0))
}

/// `fs_create_directory(path, options, flags)`, in an existing directory.
fn create_directory(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let path = path(call, args[0])?;
    let files = &mut call.state().files;
    let Some(card) = files.card.as_mut() else {
        return status(FAILED);
    };
    let parent = path.rsplit_once('\\').map_or("", |(parent, _)| parent);
    if card.has_directory(&path) || card.key(&path).is_some() || !card.has_directory(parent) {
        return status(FAILED);
    }
    card.add_directory(&path);
    files.written.push((path, None));
    status(0)
}

/// `fs_write(handle, data, length, actual)` at the file position.
fn write(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (handle, data, length, actual) = (args[0], args[1], args[2], args[3]);
    let bytes = call.guest().bytes(data, length as usize)?.to_vec();
    let files = &mut call.state().files;
    let (Some((key, position)), Some(card)) = (files.open.get_mut(&handle), files.card.as_mut())
    else {
        return status(FAILED);
    };
    let file = card
        .files
        .get_mut(key.as_str())
        .expect("an open file exists");
    let start = *position;
    if file.len() < start + bytes.len() {
        file.resize(start + bytes.len(), 0);
    }
    file[start..start + bytes.len()].copy_from_slice(&bytes);
    *position = start + bytes.len();
    files.dirty.insert(handle);
    call.guest().set_u32(actual, length)?;
    status(0)
}

fn seek(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (handle, offset, whence) = (args[0], args[1] as i32, args[2]);
    if whence != SEEK_SET || offset < 0 {
        return Err(Error::Unsupported {
            service: format!("fs_seek with origin {whence}"),
            payload: call.payload.to_owned(),
        });
    }
    let files = &mut call.state().files;
    let read_only = files.read_only.contains(&handle);
    let (Some((key, position)), Some(card)) = (files.open.get_mut(&handle), files.card.as_ref())
    else {
        return status(FAILED);
    };
    if read_only && offset as usize > card.files[key.as_str()].len() {
        return status(SEEK_OUT_OF_RANGE);
    }
    *position = offset as usize;
    status(0)
}

fn close(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let files = &mut call.state().files;
    files.read_only.remove(&args[0]);
    let Some((key, _)) = files.open.remove(&args[0]) else {
        return status(FAILED);
    };
    if files.dirty.remove(&args[0])
        && let Some(bytes) = files.card.as_ref().and_then(|card| card.files.get(&key))
    {
        files.written.push((key, Some(bytes.clone())));
    }
    status(0)
}

impl Files {
    /// The directories made and files written since the last call,
    /// `\`-separated.
    pub fn take_written(&mut self) -> Vec<(String, Option<Vec<u8>>)> {
        std::mem::take(&mut self.written)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wildcards_match_without_case() {
        assert!(matches("*.BIN", "midi-sync-1.0.0.bin"));
        assert!(matches("*", "TAKE01"));
        assert!(!matches("*.BIN", "notes.txt"));
        assert!(is_short_name("TAKE01.WAV"));
        assert!(!is_short_name("midi-sync-1.0.0.bin"));
    }
}
