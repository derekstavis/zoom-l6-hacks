//! The recorder.

use super::{Call, Service};
use crate::Error;

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "rec_file_rate" => file_rate,
        "pad_mixer_rate" => file_rate,
        _ => return None,
    })
}

/// Stock 1.10 `rec_file_rate` and `pad_mixer_rate` are each
/// `movw r0, #48000; bx lr`.
fn file_rate(_: &mut Call, _: &[u32]) -> Result<Option<u32>, Error> {
    Ok(Some(48_000))
}
