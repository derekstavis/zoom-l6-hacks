//! The sound pads: their saved assignments and the WAVs they play.
use crate::Error;
use sd_image::pad_settings::Slot;
use std::path::Path;

/// A pad's play modes, as its settings hold them.
const MODE_LOOP: u8 = 1;
const MODE_HOLD: u8 = 2;

/// A pad's WAV playing.
struct Voice {
    frames: Vec<(f32, f32)>,
    at: usize,
}

#[derive(Default)]
pub struct Pads {
    slots: [Option<Slot>; 4],
    voices: [Option<Voice>; 4],
    /// The SOUND PAD and MASTER knobs.
    knobs: (u16, u16),
}

impl Pads {
    /// No assignments yet, with the knobs at `pad` and `master`.
    pub fn with_knobs(pad: u16, master: u16) -> Self {
        Self {
            knobs: (pad, master),
            ..Self::default()
        }
    }

    /// The assignments saved in the pad settings file `data`.
    pub fn load(data: &[u8]) -> Result<Self, Error> {
        let slots = sd_image::pad_settings::slots(data).map_err(Error::Image)?;
        Ok(Self {
            slots: slots.map(Some),
            ..Self::default()
        })
    }

    /// Pad `pad` (0-3) now plays `file`, a path on the card.
    pub fn assign(&mut self, pad: usize, file: &str) {
        self.set_file(pad, Some(file));
    }

    /// Pad `pad` (0-3) now plays `file`, a path on the card, or nothing.
    /// A pad without saved settings loops at level 49.
    pub fn set_file(&mut self, pad: usize, file: Option<&str>) {
        let slot = self.slots[pad].get_or_insert(Slot {
            file: None,
            mode: 1,
            level: 49,
        });
        slot.file = file.map(str::to_string);
        if file.is_none() {
            self.voices[pad] = None;
        }
    }

    /// The SOUND PAD and MASTER knobs read `pad` and `master`.
    pub fn set_knobs(&mut self, pad: u16, master: u16) {
        self.knobs = (pad, master);
    }

    /// The user presses pad `pad`: its WAV starts from the beginning, or a
    /// looping pad that plays stops. A WAV plays only at the rate
    /// `required(format tag)` gives.
    pub fn press(
        &mut self,
        pad: usize,
        card: &Path,
        required: impl FnOnce(u16) -> Result<u32, Error>,
    ) -> Result<(), Error> {
        let Some(Slot {
            file: Some(file),
            mode,
            ..
        }) = &self.slots[pad]
        else {
            return Ok(());
        };
        if *mode == MODE_LOOP && self.voices[pad].is_some() {
            self.voices[pad] = None;
            return Ok(());
        }
        let mut volume =
            sd_image::open(card).map_err(|error| Error::Image(format!("card image: {error}")))?;
        let Ok(bytes) = volume.read(file) else {
            return Ok(());
        };
        let Some((format, rate)) = crate::device::wav_format(&bytes) else {
            return Ok(());
        };
        if rate != required(format)? {
            return Ok(());
        }
        let frames = crate::device::decode_wav(&bytes)
            .map_err(|error| Error::Image(format!("{file}: {error}")))?;
        self.voices[pad] = Some(Voice { frames, at: 0 });
        Ok(())
    }

    /// Pad `pad`'s lamp: `None` while no file is assigned, else whether it
    /// plays.
    pub fn lamp(&self, pad: usize) -> Option<bool> {
        self.slots[pad].as_ref()?.file.as_ref()?;
        Some(self.voices[pad].is_some())
    }

    /// The user lets go of pad `pad`: a hold pad stops.
    pub fn release(&mut self, pad: usize) {
        if self.slots[pad]
            .as_ref()
            .is_some_and(|slot| slot.mode == MODE_HOLD)
        {
            self.voices[pad] = None;
        }
    }

    /// The next frame of every playing pad, at its level.
    pub fn frame(&mut self) -> (f32, f32) {
        let (mut left, mut right) = (0.0, 0.0);
        for (voice, slot) in self.voices.iter_mut().zip(&self.slots) {
            let Some(playing) = voice else { continue };
            let Some((l, r)) = playing.frames.get(playing.at).copied() else {
                *voice = None;
                continue;
            };
            let slot = slot.as_ref().expect("a playing pad is assigned");
            let gain = crate::mix::pad_gain(slot.level, self.knobs);
            left += l * gain;
            right += r * gain;
            playing.at += 1;
            if playing.at == playing.frames.len() && slot.mode == MODE_LOOP {
                playing.at = 0;
            }
        }
        (left, right)
    }
}
