//! The mixer's USB audio handoffs: each block the mixer pulls playback from
//! the USB ring and pushes its capture lanes to it. Payloads hook both, as
//! rate-44k1hz+usb-host does to resample them.
use super::{Call, Service};
use crate::Error;
use crate::usb_audio::{CAPTURE_LANES, PLAYBACK_LANES};

pub fn lookup(name: &str) -> Option<Service> {
    Some(match name {
        "usb_playback_to_mixer" => playback_to_mixer,
        "usb_capture_from_mixer" => capture_from_mixer,
        _ => return None,
    })
}

/// `usb_playback_to_mixer(output, frames)`: `frames` frames of four lanes
/// from the playback ring, or `output` untouched while the ring has too
/// few.
fn playback_to_mixer(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (output, frames) = (args[0], args[1] as usize);
    let Some(pulled) = call.state().usb_audio.pull(frames) else {
        return Ok(None);
    };
    let bytes: Vec<u8> = pulled
        .iter()
        .flat_map(|lanes: &[f32; PLAYBACK_LANES]| {
            lanes.iter().flat_map(|sample| sample.to_le_bytes())
        })
        .collect();
    call.guest().write(output, &bytes)?;
    Ok(None)
}

/// `usb_capture_from_mixer(input, frames)`: `frames` frames of the model's
/// capture lanes join the capture ring.
fn capture_from_mixer(call: &mut Call, args: &[u32]) -> Result<Option<u32>, Error> {
    let (input, frames) = (args[0], args[1] as usize);
    let width = call.state().usb_audio.capture_lanes();
    let bytes = call.guest().bytes(input, frames * width * 4)?.to_vec();
    let lanes = bytes.chunks_exact(width * 4).map(|frame| {
        let mut lanes = [0.0; CAPTURE_LANES];
        for (lane, sample) in lanes.iter_mut().zip(frame.chunks_exact(4)) {
            *lane = f32::from_le_bytes(sample.try_into().unwrap());
        }
        lanes
    });
    call.state().usb_audio.push(lanes);
    Ok(None)
}
