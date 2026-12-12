//! Revision-guarded, read-only L6 DIN sweep observations.
use crate::qmp::QmpClient;
use firmware_api::l6;
use l6fw::Model;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::Instant;

pub const BREAKPOINTS: [u32; 6] = [
    l6::midi_in,
    l6::main_event_submit,
    l6::main_event_queue_reader,
    l6::mixer_setter,
    l6::mixer_din_setter_6,
    l6::mixer_set_eq,
];
const HASHES: [&str; 6] = [
    "bde29a8005d252b484e488c554b9edc0ced8c8a7ed51798266a3e01e899ca3be",
    "eb07464dbbd2039d059bf6099db705932802b8df6c2b40b6da4165c7189f62f6",
    "5ba657cc60da959e308441a4bdca68cf0340c5c845bea4709e0827329495e9dd",
    "aa3ca015977c44c3fe6cc6eb02e45b35105aa4a03bc4376cb11dad5ebd27f7cb",
    "5756fc10401b331f01dd420360cd9b26188b7cbafdb2d64628907c9c64a0b82f",
    "221471178d24fd8db720e6aca331e6ebad448b768bd0d12f3ae15c156c76e69f",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Snapshot {
    pub revision_guard: String,
    pub atomic: bool,
    pub queue_pending: u32,
    pub ring_state: Vec<u8>,
    pub ring: Vec<u8>,
    pub mixer: Vec<u8>,
    pub dispatch_map: Vec<u8>,
}

pub struct Reader {
    qmp: QmpClient,
}
impl Reader {
    pub fn new_before_checked(
        qmp: &QmpClient,
        model: Model,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Self, String> {
        if model != Model::L6 {
            return Err("DIN observation requires L6 1.20".into());
        }
        let reader = Self { qmp: qmp.clone() };
        reader.verify_before_checked(deadline, check)?;
        Ok(reader)
    }
    pub fn verify_before_checked(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<(), String> {
        for (address, expected) in BREAKPOINTS.into_iter().zip(HASHES) {
            check()?;
            let bytes = self
                .qmp
                .read_memory_before(0, address, 64, deadline)
                .map_err(|e| e.to_string())?;
            check()?;
            if format!("{:x}", Sha256::digest(bytes)) != expected {
                return Err(format!("unsupported L6 DIN routine at {address:#010x}"));
            }
        }
        Ok(())
    }
    fn read(
        &self,
        address: u32,
        len: usize,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        check()?;
        let bytes = self
            .qmp
            .read_memory_before(0, address, len, deadline)
            .map_err(|e| e.to_string())?;
        check()?;
        if bytes.len() != len {
            return Err("short L6 DIN observation".into());
        }
        Ok(bytes)
    }
    pub fn queue(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<u32, String> {
        Ok(u32::from_le_bytes(
            self.read(l6::main_event_queue_pending, 4, deadline, check)?
                .try_into()
                .unwrap(),
        ))
    }
    pub fn mixer(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        let mut result = self.read(l6::mixer_state, 0x7e, deadline, check)?;
        result.extend(self.read(l6::mixer_state_tail, 6, deadline, check)?);
        Ok(result)
    }
    pub fn ring_state(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        self.read(l6::midi_din_ring_state, 0x20, deadline, check)
    }
    pub fn ring(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        self.read(l6::midi_din_ring, 384, deadline, check)
    }
    pub fn map(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Vec<u8>, String> {
        self.read(l6::midi_cc_dispatch_map, 128, deadline, check)
    }
    pub fn snapshot(
        &self,
        deadline: Instant,
        check: &dyn Fn() -> Result<(), String>,
    ) -> Result<Snapshot, String> {
        Ok(Snapshot {
            revision_guard: "l6_1_20_din_dispatch_sites".into(),
            atomic: false,
            queue_pending: self.queue(deadline, check)?,
            ring_state: self.ring_state(deadline, check)?,
            ring: self.ring(deadline, check)?,
            mixer: self.mixer(deadline, check)?,
            dispatch_map: self.map(deadline, check)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires L6_DIN_STOCK_MAIN"]
    fn supported_stock_matches_all_dispatch_guards() {
        let image = std::fs::read(std::env::var("L6_DIN_STOCK_MAIN").unwrap()).unwrap();
        assert_eq!(
            format!("{:x}", Sha256::digest(&image)),
            Model::L6.stock_main_sha256()
        );
        for (address, expected) in BREAKPOINTS.into_iter().zip(HASHES) {
            let offset = (address - Model::L6.main_base()) as usize;
            assert_eq!(
                format!("{:x}", Sha256::digest(&image[offset..offset + 64])),
                expected
            );
        }
    }
}
