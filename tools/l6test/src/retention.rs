//! What a passing case keeps. Its result, identity and logs stay; the card,
//! NOR state, firmware copies and traces its guest wrote are removed, since a
//! pass is not investigated from them and they fill the disk across a suite.
use std::{fs, io, path::Path};

/// Extensions of the evidence a passing case keeps: results, identities,
/// progress, logs and display captures.
const KEPT: [&str; 6] = ["json", "jsonl", "log", "md", "txt", "png"];

/// Remove everything but evidence from a passing case's directory. Returns
/// the bytes removed, as their apparent sizes.
pub(crate) fn prune(dir: &Path) -> io::Result<u64> {
    let mut removed = 0;
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let kind = entry.file_type()?;
        if kind.is_dir() {
            removed += prune(&path)?;
            // Leave a directory only while it still holds evidence.
            if fs::read_dir(&path)?.next().is_none() {
                fs::remove_dir(&path)?;
            }
        } else if !path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| KEPT.contains(&extension))
        {
            removed += if kind.is_file() {
                entry.metadata()?.len()
            } else {
                0
            };
            fs::remove_file(&path)?;
        }
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_evidence_and_removes_guest_and_fixture_data() {
        let dir = std::env::temp_dir().join(format!("l6test-prune-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        for (path, bytes) in [
            ("result.json", &b"{}"[..]),
            ("progress.jsonl", b"{}\n"),
            ("stdout.log", b"log"),
            ("updated-references.txt", b"a.png"),
            ("display.png", b"png"),
            ("card.img", b"card"),
            ("engine.trace", b"trace"),
            ("state/main-nor.bin", b"nor"),
            ("sd-stock-firmware/main_firmware.bin", b"main"),
            ("restart/stderr.log", b"restart"),
            ("restart/card.img", b"card"),
        ] {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
        }
        assert_eq!(prune(&dir).unwrap(), 4 + 5 + 3 + 4 + 4);
        let mut left = Vec::new();
        let mut stack = vec![dir.clone()];
        while let Some(next) = stack.pop() {
            for entry in fs::read_dir(next).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else {
                    left.push(path.strip_prefix(&dir).unwrap().to_owned());
                }
            }
        }
        left.sort();
        let left = left
            .iter()
            .map(|path| path.to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            left,
            [
                "display.png",
                "progress.jsonl",
                "restart/stderr.log",
                "result.json",
                "stdout.log",
                "updated-references.txt"
            ]
        );
        assert!(!dir.join("state").exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
