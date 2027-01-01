//! USB audio: the interface mode, the streaming alternates, the rings the
//! firmware's mixer handoffs fill and drain, and the host's timed
//! isochronous bursts.
//!
//! The host engine sends a burst as one request: per microframe, an OUT
//! packet for the playback endpoint and room for an IN packet from the
//! capture endpoint. As in QEMU, each microframe is transferred at its own
//! guest time, 125 µs apart, and the reply goes back when the last one has.
//! The device interleaves them with the mixer's blocks, so OUT packets reach
//! the playback ring before the blocks that play them.
use std::collections::VecDeque;

/// The audio streaming interfaces: playback (OUT 0x02) and capture
/// (IN 0x81).
pub const PLAYBACK_INTERFACE: u8 = 1;
pub const CAPTURE_INTERFACE: u8 = 2;
pub const PLAYBACK_ENDPOINT: u8 = 0x02;
pub const CAPTURE_ENDPOINT: u8 = 0x81;
/// On the L6max alternate 1 carries 24-bit PCM in 32-bit slots, alternate
/// 2 32-bit floats, both ways. On the L6 alternate 1 carries two channels
/// of PCM, 2 every channel as PCM and 3 every channel as floats.
const ALTERNATE_FLOAT: u8 = 2;
const L6_ALTERNATE_STEREO: u8 = 1;
const L6_ALTERNATE_FLOAT: u8 = 3;
/// The mixer hands the USB path four playback lanes and up to fourteen
/// capture lanes per frame. The L6max's are its twelve strips, then the
/// main mix; the L6's are the main mix, then its ten strips.
pub const PLAYBACK_LANES: usize = 4;
pub const CAPTURE_LANES: usize = 14;
pub const L6_CAPTURE_LANES: usize = 12;
const MASTER_LANE: usize = 12;
const MICROFRAME_US: u64 = 125;
const MICROFRAMES_PER_SECOND: u64 = 8_000;
/// Playback starts once this many frames wait in its ring, and capture
/// keeps this many when a burst starts: the margin between the block grid
/// and the microframes.
const PLAYBACK_START_FRAMES: usize = 128;
const CAPTURE_LEAD_FRAMES: usize = 128;
/// Neither ring holds more than this; the oldest frames go.
const RING_FRAMES: usize = 4_096;

/// One timed burst in progress.
struct Burst {
    sequence: u32,
    start_us: u64,
    count: usize,
    done: usize,
    capture: Option<usize>,
    playback: bool,
    /// Each microframe's OUT packet.
    packets: Vec<Vec<u8>>,
    reply: Vec<u8>,
}

#[derive(Default)]
pub struct UsbAudio {
    /// The L6's interfaces and lanes rather than the L6max's.
    pub l6: bool,
    /// Stereo Mix rather than Multi Track.
    pub stereo_mix: bool,
    /// While the device restarts in a new mode: when it runs again.
    pub restart_at_ms: Option<u64>,
    alternates: [u8; 2],
    playback: VecDeque<[f32; PLAYBACK_LANES]>,
    playing: bool,
    capture: VecDeque<[f32; CAPTURE_LANES]>,
    /// Microframes the capture endpoint has sent, which set the next IN
    /// packet's frame count.
    microframes: u64,
    burst: Option<Burst>,
}

/// A finished burst's reply: its sequence and either its per-microframe
/// statuses and data or an error number.
pub type Reply = (u32, Result<Vec<u8>, i32>);

impl UsbAudio {
    pub fn new(model: l6fw::Model) -> Self {
        Self {
            l6: model == l6fw::Model::L6,
            ..Self::default()
        }
    }

    /// The mode changes: the USB device stops and starts again
    /// `USB_AUDIO_MODE_RESTART_MS` later. A burst in progress ends.
    pub fn set_mode(&mut self, stereo_mix: bool, now_ms: u64) -> Option<Reply> {
        if stereo_mix == self.stereo_mix {
            return None;
        }
        self.stereo_mix = stereo_mix;
        self.restart_at_ms = Some(now_ms + firmware_api::l6max::USB_AUDIO_MODE_RESTART_MS);
        self.reset()
    }

    /// The host configures the device again, or it restarts: every
    /// streaming interface returns to alternate 0.
    pub fn reset(&mut self) -> Option<Reply> {
        self.alternates = [0; 2];
        self.playback.clear();
        self.capture.clear();
        self.playing = false;
        self.burst
            .take()
            .map(|burst| (burst.sequence, Err(libc::ENODEV)))
    }

    pub fn set_interface(&mut self, interface: u8, alternate: u8) {
        match interface {
            PLAYBACK_INTERFACE => {
                self.alternates[0] = alternate;
                self.playback.clear();
                self.playing = false;
            }
            CAPTURE_INTERFACE => {
                self.alternates[1] = alternate;
                self.capture.clear();
                self.microframes = 0;
            }
            _ => {}
        }
    }

    pub fn idle(&self) -> bool {
        self.alternates == [0; 2]
    }

    pub fn playback_open(&self) -> bool {
        self.alternates[0] != 0
    }

    pub fn capture_open(&self) -> bool {
        self.alternates[1] != 0
    }

    /// Whether interface `index`'s alternate carries two channels.
    fn two_channel(&self, index: usize) -> bool {
        self.stereo_mix || (self.l6 && self.alternates[index] == L6_ALTERNATE_STEREO)
    }

    fn float(&self, index: usize) -> bool {
        let float = if self.l6 {
            L6_ALTERNATE_FLOAT
        } else {
            ALTERNATE_FLOAT
        };
        self.alternates[index] == float
    }

    /// The capture lanes the mixer hands over each frame.
    pub fn capture_lanes(&self) -> usize {
        if self.l6 {
            L6_CAPTURE_LANES
        } else {
            CAPTURE_LANES
        }
    }

    fn master_lane(&self) -> usize {
        if self.l6 { 0 } else { MASTER_LANE }
    }

    fn playback_channels(&self) -> usize {
        if self.two_channel(0) {
            2
        } else {
            PLAYBACK_LANES
        }
    }

    fn capture_channels(&self) -> usize {
        if self.two_channel(1) {
            2
        } else {
            self.capture_lanes()
        }
    }

    /// Start a burst the host asked for, as QEMU checks it: the endpoints
    /// must be open, and each microframe carries a length and its packet.
    pub fn start_burst(
        &mut self,
        sequence: u32,
        endpoints: u32,
        data: &[u8],
        now_us: u64,
    ) -> Result<(), i32> {
        if self.burst.is_some() {
            return Err(libc::EBUSY);
        }
        let (input, output) = ((endpoints & 0xff) as u8, ((endpoints >> 8) & 0xff) as u8);
        let open = (input == 0 || (input == CAPTURE_ENDPOINT && self.capture_open()))
            && (output == 0 || (output == PLAYBACK_ENDPOINT && self.playback_open()));
        if endpoints >> 16 != 0 || (input == 0 && output == 0) || !open || data.len() < 4 {
            return Err(libc::EINVAL);
        }
        let count = usize::from(u16::from_le_bytes([data[0], data[1]]));
        let max_in = usize::from(u16::from_le_bytes([data[2], data[3]]));
        if count == 0 || (max_in != 0) != (input != 0) || max_in > 1024 {
            return Err(libc::EINVAL);
        }
        let mut packets = Vec::new();
        if output != 0 {
            let mut offset = 4;
            for _ in 0..count {
                let length = data
                    .get(offset..offset + 2)
                    .map(|bytes| usize::from(u16::from_le_bytes([bytes[0], bytes[1]])))
                    .ok_or(libc::EINVAL)?;
                let packet = data
                    .get(offset + 2..offset + 2 + length)
                    .ok_or(libc::EINVAL)?;
                packets.push(packet.to_vec());
                offset += 2 + length;
            }
        }
        // The capture ring keeps a margin over the block grid.
        while self.capture.len() > CAPTURE_LEAD_FRAMES {
            self.capture.pop_front();
        }
        self.burst = Some(Burst {
            sequence,
            start_us: now_us,
            count,
            done: 0,
            capture: (input != 0).then_some(max_in),
            playback: output != 0,
            packets,
            reply: Vec::new(),
        });
        Ok(())
    }

    /// Transfer each microframe due by `now_us`; the burst's reply once
    /// the last one has gone.
    pub fn run_burst(&mut self, now_us: u64, usb_rate: u32) -> Option<Reply> {
        let mut burst = self.burst.take()?;
        while burst.done < burst.count
            && burst.start_us + burst.done as u64 * MICROFRAME_US <= now_us
        {
            let mut out_status = 0i32;
            if burst.playback {
                let packet = std::mem::take(&mut burst.packets[burst.done]);
                out_status = self.receive(&packet);
            }
            let mut data = Vec::new();
            let mut in_status = 0i32;
            if let Some(most) = burst.capture {
                match self.send(usb_rate, most) {
                    Ok(bytes) => {
                        in_status = bytes.len() as i32;
                        data = bytes;
                    }
                    Err(errno) => in_status = -errno,
                }
            }
            burst.reply.extend_from_slice(&out_status.to_le_bytes());
            burst.reply.extend_from_slice(&in_status.to_le_bytes());
            burst.reply.extend_from_slice(&data);
            burst.done += 1;
        }
        if burst.done == burst.count {
            return Some((burst.sequence, Ok(burst.reply)));
        }
        self.burst = Some(burst);
        None
    }

    /// When the next microframe falls due, if a burst is in progress.
    pub fn next_microframe_us(&self) -> Option<u64> {
        self.burst
            .as_ref()
            .map(|burst| burst.start_us + burst.done as u64 * MICROFRAME_US)
    }

    /// An OUT packet's frames join the playback ring. Its status, as
    /// QEMU's transfer gives it: 0.
    fn receive(&mut self, packet: &[u8]) -> i32 {
        let channels = self.playback_channels();
        let float = self.float(0);
        for frame in packet.chunks_exact(channels * 4) {
            let mut lanes = [0.0; PLAYBACK_LANES];
            for (lane, sample) in lanes.iter_mut().zip(frame.chunks_exact(4)) {
                *lane = decode(sample.try_into().unwrap(), float);
            }
            self.playback.push_back(lanes);
        }
        while self.playback.len() > RING_FRAMES {
            self.playback.pop_front();
        }
        0
    }

    /// The next IN packet: this microframe's frames at the USB rate, when
    /// the capture ring has them.
    fn send(&mut self, usb_rate: u32, most: usize) -> Result<Vec<u8>, i32> {
        let rate = u64::from(usb_rate);
        let frames = ((self.microframes + 1) * rate / MICROFRAMES_PER_SECOND
            - self.microframes * rate / MICROFRAMES_PER_SECOND) as usize;
        self.microframes += 1;
        let channels = self.capture_channels();
        if self.capture.len() < frames || frames * channels * 4 > most {
            return Err(libc::EAGAIN);
        }
        let float = self.float(1);
        let first = if channels == 2 { self.master_lane() } else { 0 };
        let mut bytes = Vec::with_capacity(frames * channels * 4);
        for lanes in self.capture.drain(..frames) {
            for sample in &lanes[first..first + channels] {
                bytes.extend_from_slice(&encode(*sample, float));
            }
        }
        Ok(bytes)
    }

    /// The firmware's playback handoff: `frames` frames from the ring, or
    /// none while it fills.
    pub fn pull(&mut self, frames: usize) -> Option<Vec<[f32; PLAYBACK_LANES]>> {
        if !self.playing && self.playback.len() >= PLAYBACK_START_FRAMES.max(frames) {
            self.playing = true;
        }
        if !self.playing || self.playback.len() < frames {
            self.playing = false;
            return None;
        }
        Some(self.playback.drain(..frames).collect())
    }

    /// The firmware's capture handoff: frames join the capture ring.
    pub fn push(&mut self, frames: impl IntoIterator<Item = [f32; CAPTURE_LANES]>) {
        self.capture.extend(frames);
        while self.capture.len() > RING_FRAMES {
            self.capture.pop_front();
        }
    }
}

/// A frame's capture lanes: each strip before its fader, as the recorder
/// takes them, then the main mix. The order is the multitrack interface's
/// channels with the main mix last; Stereo Mix sends the main mix only.
pub fn capture_lanes(sources: &[(f32, f32)], mixed: (f32, f32)) -> [f32; CAPTURE_LANES] {
    let mut lanes = [0.0; CAPTURE_LANES];
    for (lane, sample) in lanes.iter_mut().zip(crate::mix::pre_fader(sources)) {
        *lane = sample;
    }
    lanes[MASTER_LANE] = mixed.0;
    lanes[MASTER_LANE + 1] = mixed.1;
    lanes
}

fn decode(sample: [u8; 4], float: bool) -> f32 {
    if float {
        f32::from_le_bytes(sample)
    } else {
        (i32::from_le_bytes(sample) >> 8) as f32 / 8_388_608.0
    }
}

fn encode(sample: f32, float: bool) -> [u8; 4] {
    if float {
        sample.to_le_bytes()
    } else {
        let value = (f64::from(sample.clamp(-1.0, 1.0)) * 8_388_607.0).round() as i32;
        (value << 8).to_le_bytes()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn burst(count: u16, packet: &[u8]) -> Vec<u8> {
        let mut data = count.to_le_bytes().to_vec();
        data.extend_from_slice(&56u16.to_le_bytes());
        for _ in 0..count {
            data.extend_from_slice(&(packet.len() as u16).to_le_bytes());
            data.extend_from_slice(packet);
        }
        data
    }

    #[test]
    fn a_burst_plays_and_captures_one_microframe_at_a_time() {
        let mut usb = UsbAudio {
            stereo_mix: true,
            ..Default::default()
        };
        let endpoints = u32::from(CAPTURE_ENDPOINT) | u32::from(PLAYBACK_ENDPOINT) << 8;
        assert_eq!(
            usb.start_burst(1, endpoints, &burst(2, &[0; 48]), 0),
            Err(libc::EINVAL)
        );
        usb.set_interface(PLAYBACK_INTERFACE, 1);
        usb.set_interface(CAPTURE_INTERFACE, 2);
        let half = ((1i32 << 22) << 8).to_le_bytes();
        let packet: Vec<u8> = (0..12).flat_map(|_| half).collect();
        usb.start_burst(7, endpoints, &burst(2, &packet), 1_000)
            .unwrap();
        usb.push(std::iter::repeat_n([0.25; CAPTURE_LANES], 6));
        assert!(usb.run_burst(999, 48_000).is_none());
        assert!(usb.run_burst(1_000, 48_000).is_none());
        let (sequence, reply) = usb.run_burst(1_125, 48_000).unwrap();
        assert_eq!(sequence, 7);
        let reply = reply.unwrap();
        // Six float frames of the main mix, then an empty ring.
        assert_eq!(&reply[..8], &[0, 0, 0, 0, 48, 0, 0, 0]);
        assert_eq!(f32::from_le_bytes(reply[8..12].try_into().unwrap()), 0.25);
        assert_eq!(&reply[56..60], &[0; 4]);
        assert_eq!(&reply[60..64], &(-libc::EAGAIN).to_le_bytes());
        assert_eq!(usb.playback.len(), 12);
        assert_eq!(usb.playback[0][..2], [0.5, 0.5]);
    }

    #[test]
    fn capture_packets_follow_the_usb_rate() {
        let mut usb = UsbAudio {
            stereo_mix: true,
            ..Default::default()
        };
        usb.set_interface(CAPTURE_INTERFACE, 1);
        usb.push(std::iter::repeat_n([0.0; CAPTURE_LANES], 1_000));
        let sizes: Vec<_> = (0..8)
            .map(|_| usb.send(44_100, 56).unwrap().len() / 8)
            .collect();
        assert_eq!(sizes.iter().sum::<usize>(), 44);
        assert!(sizes.iter().all(|frames| matches!(frames, 5 | 6)));
    }

    #[test]
    fn playback_waits_for_its_margin() {
        let mut usb = UsbAudio::default();
        usb.set_interface(PLAYBACK_INTERFACE, 2);
        usb.playback
            .extend(std::iter::repeat_n([0.0; PLAYBACK_LANES], 100));
        assert!(usb.pull(64).is_none());
        usb.playback
            .extend(std::iter::repeat_n([0.0; PLAYBACK_LANES], 100));
        for _ in 0..3 {
            assert_eq!(usb.pull(64).map(|frames| frames.len()), Some(64));
        }
        assert!(usb.pull(64).is_none());
    }
}
