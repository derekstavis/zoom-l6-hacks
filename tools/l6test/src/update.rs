//! Managed update fixtures: the package an update case stages on its card.
use crate::nodes::{Blob, Patched};
use l6fw::Model;
use sha2::{Digest, Sha256};
use std::fs;

/// What the case boots before the update: its package and MAIN hashes.
pub(crate) struct Boot {
    pub(crate) package: String,
    pub(crate) main: String,
}

/// The package `fixture` stages, from the stock `source` the case boots and,
/// for a patched update, the browser-patched update. Checks that the case
/// boots the pinned stock package the update starts from.
pub(crate) fn stage(
    fixture: smoke_core::UpdateFixture,
    source: &Blob,
    boot: &Boot,
    patched: Option<&Patched>,
) -> Result<Vec<u8>, String> {
    let source_bytes = fs::read(&source.path).map_err(|e| e.to_string())?;
    if matches!(
        fixture,
        smoke_core::UpdateFixture::L6Stock | smoke_core::UpdateFixture::L6Matching
    ) {
        let hash = format!("{:x}", Sha256::digest(&source_bytes));
        if (fixture == smoke_core::UpdateFixture::L6Stock
            && hash != smoke_core::firmware::STOCK_L6_PACKAGE_SHA256)
            || boot.package != hash
        {
            return Err("L6 update requires the pinned stock package".into());
        }
        if l6fw::model_from_package(&source_bytes).map_err(|e| e.to_string())? != Model::L6 {
            return Err("L6 update package model mismatch".into());
        }
        let (_, segments) = l6fw::unpack_bytes(&source_bytes)?;
        let main = segments
            .get("main_firmware.bin")
            .ok_or("L6 update package has no MAIN")?;
        if format!("{:x}", Sha256::digest(main)) != boot.main {
            return Err("L6 update package MAIN differs from selected firmware".into());
        }
        Ok(source_bytes)
    } else if fixture.is_patched() {
        let stock_hash = format!("{:x}", Sha256::digest(&source_bytes));
        if stock_hash
            != if fixture.is_l6() {
                smoke_core::firmware::STOCK_L6_PACKAGE_SHA256
            } else {
                smoke_core::firmware::STOCK_L6MAX_PACKAGE_SHA256
            }
            || boot.package != stock_hash
        {
            return Err("patched update requires the pinned stock package".into());
        }
        let patched = patched.ok_or("missing patched update")?;
        let bytes = fs::read(&patched.package.path).map_err(|e| e.to_string())?;
        if fixture.is_l6() {
            if l6fw::model_from_package(&bytes).map_err(|e| e.to_string())? != Model::L6 {
                return Err("patched L6 update package model mismatch".into());
            }
            l6fw::unpack_bytes(&bytes)?;
            let version = Model::L6.main_trailer_offset() + 4;
            if bytes.get(version..version + 4) != Some(Model::L6.patched_version().as_slice()) {
                return Err("patched L6 update must carry the patched version".into());
            }
        } else {
            l6fw::update::validate(&bytes).map_err(|e| e.to_string())?;
            l6max_host::package::check_layout(&bytes).map_err(|e| e.to_string())?;
            l6max_host::update_bootloader::validate(&bytes).map_err(|e| e.to_string())?;
            if bytes.get(0x1a31fc..0x1a3200) != Some(Model::L6max.patched_version().as_slice()) {
                return Err("patched L6max update must carry the patched version".into());
            }
        }
        if patched.package.sha256 != format!("{:x}", Sha256::digest(&bytes)) {
            return Err("patched update differs from its recorded identity".into());
        }
        Ok(bytes)
    } else {
        checked_update(source_bytes, Some(&boot.package), fixture)
    }
}

pub(crate) fn check_l6_patched_main(main: &[u8], stock_sha256: &str) -> Result<(), String> {
    if format!("{:x}", Sha256::digest(main)) == stock_sha256 {
        return Err("patched L6 update MAIN must differ from stock".into());
    }
    Ok(())
}

/// The same synthetic bad-checksum package used by the legacy L6max lifecycle.
pub(crate) fn synthetic_update(
    mut package: Vec<u8>,
    fixture: smoke_core::UpdateFixture,
) -> Result<Vec<u8>, String> {
    l6fw::update::validate(&package).map_err(|error| error.to_string())?;
    for offset in [0x1a31fc, 0x1a81fc] {
        package[offset..offset + 4].copy_from_slice(&Model::L6max.patched_version());
    }
    package[0x1a71fc..0x1a7200].copy_from_slice(b"0101");
    package[0x21c..0x220].copy_from_slice(&0x13579bdfu32.to_le_bytes());
    package[0x1a321c..0x1a3220].copy_from_slice(&0x2468ace0u32.to_le_bytes());
    match fixture {
        smoke_core::UpdateFixture::BadChecksum => {
            if !l6fw::update::validate(&package)
                .is_err_and(|error| error.to_string().contains("checksum"))
            {
                return Err("synthetic update did not have the intended checksum failure".into());
            }
        }
        smoke_core::UpdateFixture::PatchedMidi
        | smoke_core::UpdateFixture::PatchedDin
        | smoke_core::UpdateFixture::PatchedMidiRecorder
        | smoke_core::UpdateFixture::PatchedKnob
        | smoke_core::UpdateFixture::PatchedKnobMidi
        | smoke_core::UpdateFixture::PatchedRate
        | smoke_core::UpdateFixture::L6PatchedRate
        | smoke_core::UpdateFixture::BadChecksumStock
        | smoke_core::UpdateFixture::L6Stock
        | smoke_core::UpdateFixture::L6Matching
        | smoke_core::UpdateFixture::L6PatchedMidi
        | smoke_core::UpdateFixture::L6PatchedMidiRecorder => {
            return Err("update is not synthetic".into());
        }
        smoke_core::UpdateFixture::SyntheticValid => {
            l6fw::update::recompute_checksum(&mut package).map_err(|error| error.to_string())?;
            l6fw::update::validate(&package).map_err(|error| error.to_string())?;
        }
    }
    Ok(package)
}

pub(crate) fn checked_update(
    source_bytes: Vec<u8>,
    recorded: Option<&str>,
    fixture: smoke_core::UpdateFixture,
) -> Result<Vec<u8>, String> {
    let source_hash = format!("{:x}", Sha256::digest(&source_bytes));
    if source_hash != smoke_core::firmware::STOCK_L6MAX_PACKAGE_SHA256
        || recorded != Some(source_hash.as_str())
    {
        return Err("bad-checksum update needs the hash-pinned L6max 1.10 package matching its staged identity".into());
    }
    if fixture == smoke_core::UpdateFixture::BadChecksumStock {
        l6fw::update::validate(&source_bytes).map_err(|error| error.to_string())?;
        let mut corrupt = source_bytes;
        corrupt[0x1fc] ^= 1;
        if !l6fw::update::validate(&corrupt)
            .is_err_and(|error| error.to_string().contains("checksum"))
        {
            return Err("stock update did not have the intended checksum failure".into());
        }
        Ok(corrupt)
    } else {
        synthetic_update(source_bytes, fixture)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn l6_patched_main_cannot_be_identical_to_stock() {
        use sha2::{Digest, Sha256};
        let stock = b"stock firmware";
        let digest = format!("{:x}", Sha256::digest(stock));
        assert!(super::check_l6_patched_main(stock, &digest).is_err());
        assert!(super::check_l6_patched_main(b"patched firmware", &digest).is_ok());
    }
    #[test]
    fn bad_checksum_fixture_rejects_invalid_source() {
        assert!(synthetic_update(vec![0; 100], smoke_core::UpdateFixture::BadChecksum).is_err());
        assert!(
            checked_update(
                vec![0; 100],
                Some(smoke_core::firmware::STOCK_L6MAX_PACKAGE_SHA256),
                smoke_core::UpdateFixture::BadChecksum
            )
            .is_err()
        );
    }

    #[test]
    #[ignore = "requires L6MAX_UPDATE_TEST_PACKAGE pointing at stock 1.10"]
    fn stock_bad_checksum_fixture_flips_only_checksum_byte() {
        let original = fs::read(std::env::var_os("L6MAX_UPDATE_TEST_PACKAGE").unwrap()).unwrap();
        let fixture = smoke_core::UpdateFixture::BadChecksumStock;
        let hash = smoke_core::firmware::STOCK_L6MAX_PACKAGE_SHA256;
        assert!(checked_update(original.clone(), Some("incorrect"), fixture).is_err());
        let mut altered = original.clone();
        altered[0x300] ^= 1;
        assert!(checked_update(altered, Some(hash), fixture).is_err());
        let corrupt = checked_update(original.clone(), Some(hash), fixture).unwrap();
        let mut expected = original;
        expected[0x1fc] ^= 1;
        assert_eq!(corrupt, expected);
        assert!(
            l6fw::update::validate(&corrupt)
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
    }

    #[test]
    #[ignore = "requires L6MAX_UPDATE_TEST_PACKAGE pointing at stock 1.10"]
    fn bad_checksum_fixture_matches_legacy_mutations() {
        let path = std::env::var_os("L6MAX_UPDATE_TEST_PACKAGE").unwrap();
        let original = fs::read(path).unwrap();
        assert!(
            checked_update(
                original.clone(),
                Some("incorrect identity"),
                smoke_core::UpdateFixture::BadChecksum
            )
            .is_err()
        );
        let mut changed = original.clone();
        changed[0x300] ^= 1;
        assert!(
            checked_update(
                changed,
                Some(smoke_core::firmware::STOCK_L6MAX_PACKAGE_SHA256),
                smoke_core::UpdateFixture::BadChecksum
            )
            .is_err()
        );
        let mutated =
            synthetic_update(original.clone(), smoke_core::UpdateFixture::BadChecksum).unwrap();
        let valid =
            synthetic_update(original.clone(), smoke_core::UpdateFixture::SyntheticValid).unwrap();
        assert!(l6fw::update::validate(&valid).is_ok());
        assert_eq!(&valid[0x200..], &mutated[0x200..]);
        assert_ne!(&valid[0x1fc..0x200], &mutated[0x1fc..0x200]);
        let mut expected = original;
        for offset in [0x1a31fc, 0x1a81fc] {
            expected[offset..offset + 4].copy_from_slice(&Model::L6max.patched_version());
        }
        expected[0x1a71fc..0x1a7200].copy_from_slice(b"0101");
        expected[0x21c..0x220].copy_from_slice(&0x13579bdfu32.to_le_bytes());
        expected[0x1a321c..0x1a3220].copy_from_slice(&0x2468ace0u32.to_le_bytes());
        assert_eq!(mutated, expected);
        assert!(
            l6fw::update::validate(&mutated)
                .unwrap_err()
                .to_string()
                .contains("checksum")
        );
    }
}
