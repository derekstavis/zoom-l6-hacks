//! The executables a run uses, hashed once and then checked by file stamp.
//!
//! A case used to hash its runner and QEMU before and after it ran. The
//! content cannot change without the file's stamp changing in practice, so a
//! run hashes each executable the first time it is used, compares stamps on
//! every later use, and hashes every pinned executable again once at the end.
use crate::hashing::hash;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    size: u64,
    modified_ns: i128,
}

fn stamp(path: &Path) -> Result<Stamp, String> {
    let metadata = fs::metadata(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(Stamp {
        device: metadata.dev(),
        inode: metadata.ino(),
        size: metadata.size(),
        modified_ns: i128::from(metadata.mtime()) * 1_000_000_000
            + i128::from(metadata.mtime_nsec()),
    })
}

#[derive(Default)]
pub(crate) struct Pins(Mutex<BTreeMap<PathBuf, (String, Stamp)>>);

impl Pins {
    /// The SHA-256 of `path`, hashed on first use. Fails if the file changed
    /// since then.
    pub(crate) fn sha256(&self, path: &Path) -> Result<String, String> {
        let current = stamp(path)?;
        let mut pins = self.0.lock().unwrap();
        if let Some((sha256, pinned)) = pins.get(path) {
            return if *pinned == current {
                Ok(sha256.clone())
            } else {
                Err(format!("{} changed during the run", path.display()))
            };
        }
        let sha256 = hash(path)?;
        pins.insert(path.to_owned(), (sha256.clone(), current));
        Ok(sha256)
    }

    /// The pinned executables whose content no longer matches.
    pub(crate) fn changed(&self) -> Vec<PathBuf> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .filter(|(path, (sha256, _))| hash(path).ok().as_ref() != Some(sha256))
            .map(|(path, _)| path.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_once_and_detects_a_replaced_file() {
        let dir = std::env::temp_dir().join(format!("l6test-pins-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tool");
        fs::write(&path, b"one").unwrap();
        let pins = Pins::default();
        let first = pins.sha256(&path).unwrap();
        assert_eq!(pins.sha256(&path).unwrap(), first);
        assert!(pins.changed().is_empty());
        // A replacement is a new inode, so its stamp differs.
        let replacement = dir.join("tool.new");
        fs::write(&replacement, b"two").unwrap();
        fs::rename(&replacement, &path).unwrap();
        assert!(pins.sha256(&path).is_err());
        assert_eq!(pins.changed(), [path]);
        fs::remove_dir_all(dir).unwrap();
    }
}
