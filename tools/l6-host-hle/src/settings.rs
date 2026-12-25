//! What the device keeps across power cycles: MAIN NOR, whose settings
//! banks hold the global settings and mixer, and the panel's RTC calendar.
//! `l6nor` reads and writes both in the formats QEMU persists, so a state
//! directory works with either machine.
use l6nor::bank::{self, ActiveBank};
use l6nor::catalog::Catalog;
use l6nor::rtc::PanelRtc;
use l6nor::settings::{FieldValue, Settings};

/// QEMU reports slot 0 and this marker on a fresh device.
pub const NO_BANK_MARKER: u32 = 3;

pub struct Persistent {
    pub catalog: Catalog,
    /// The MAIN NOR image.
    pub nor: Vec<u8>,
    /// The settings in use: the active bank's, or the defaults.
    pub settings: Settings,
    pub rtc: PanelRtc,
    /// The panel MCU's flash, or none while it is blank.
    pub panel_flash: Option<Vec<u8>>,
    pub nor_changed: bool,
    pub rtc_changed: bool,
    pub panel_changed: bool,
}

/// The settings catalog of the MAIN the HLE models.
pub fn catalog() -> Result<Catalog, String> {
    l6nor::catalog::embedded()
        .into_iter()
        .find(|catalog| catalog.model == l6fw::Model::L6max && catalog.system_version == "0110")
        .ok_or_else(|| "no settings catalog for L6max MAIN 1.10".into())
}

impl Persistent {
    /// A device with `nor` and `rtc` as persisted, or blank ones.
    pub fn l6max(nor: Option<Vec<u8>>, rtc: Option<&[u8]>) -> Result<Self, String> {
        let catalog = catalog()?;
        let nor = nor.unwrap_or_else(|| vec![0xff; l6nor::nor::MAIN_NOR_SIZE]);
        let settings = match bank::payload(&nor, &catalog) {
            Some(payload) => Settings::from_payload(&catalog, payload)?,
            None => Settings::defaults(&catalog),
        };
        let rtc = match rtc {
            Some(bytes) => PanelRtc::from_bytes(bytes)?,
            None => PanelRtc::seed(),
        };
        Ok(Self {
            catalog,
            nor,
            settings,
            rtc,
            panel_flash: None,
            nor_changed: false,
            rtc_changed: false,
            panel_changed: false,
        })
    }

    /// The bank `cfg_runtime_init` selects: slot 1 or 2 and its marker, or
    /// slot 0 when none is valid.
    pub fn active_bank(&self) -> [u32; 2] {
        bank::active(&self.nor, &self.catalog).map_or([0, NO_BANK_MARKER], |bank| {
            [bank.slot as u32 + 1, bank.marker]
        })
    }

    pub fn get(&self, name: &str) -> Result<i64, String> {
        match self.settings.get(name)? {
            FieldValue::Int(value) => Ok(value),
            FieldValue::Bytes(_) => Err(format!("setting {name} is not a number")),
        }
    }

    /// Mixer block `name` (a scene, "current" or "scratch") as saved.
    pub fn mixer_block(&self, name: &str) -> Result<Vec<u8>, String> {
        let mixer = &self.catalog.mixer;
        let index = mixer
            .blocks
            .iter()
            .position(|block| block.name == name)
            .ok_or_else(|| format!("no mixer block {name}"))?;
        let start = self
            .settings
            .entries()
            .into_iter()
            .find(|(path, ..)| *path == format!("mixer.{name}.channel[0].mute"))
            .map(|(_, offset, _)| offset)
            .ok_or_else(|| format!("mixer block {index} has no first record"))?;
        Ok(self.settings.payload()[start..start + mixer.block_size].to_vec())
    }

    pub fn set(&mut self, name: &str, value: i64) -> Result<(), String> {
        self.settings.set(name, &FieldValue::Int(value))
    }

    /// Whether startup runs first-boot setup: the Date/Time editor, then
    /// the Battery Type choice.
    pub fn setup_required(&self) -> Result<bool, String> {
        Ok(self.get("setup_required")? != 0)
    }

    /// Take the settings from the active bank again, after the NOR changed.
    pub fn reload(&mut self) -> Result<(), String> {
        if let Some(payload) = bank::payload(&self.nor, &self.catalog) {
            self.settings = Settings::from_payload(&self.catalog, payload)?;
        }
        Ok(())
    }

    /// Commit `payload` with the firmware's bank sequence.
    pub fn store(&mut self, payload: &[u8]) -> Result<ActiveBank, String> {
        let active = bank::store(&mut self.nor, &self.catalog, payload)?;
        self.settings = Settings::from_payload(&self.catalog, payload)?;
        self.nor_changed = true;
        Ok(active)
    }

    /// Write what changed into the state directory `directory`.
    /// The MAIN NOR carries an update for the application to finish.
    pub fn update_pending(&self) -> bool {
        let marker = &self.nor[l6nor::nor::UPDATE_MARKER..];
        marker.starts_with(b"FW UPDT\0") && !marker[8..].starts_with(b"FW UPDT ERR\0")
    }

    /// Set or clear the update marker in MAIN NOR.
    pub fn set_update_marker(&mut self, pending: bool) {
        let marker = &mut self.nor[l6nor::nor::UPDATE_MARKER..l6nor::nor::UPDATE_MARKER + 20];
        marker.fill(0xff);
        if pending {
            marker[..8].copy_from_slice(b"FW UPDT\0");
        }
        self.nor_changed = true;
    }

    /// The running MAIN's four-digit version, from its trailer in NOR.
    pub fn main_version(&self) -> Option<[u8; 4]> {
        let offset = l6nor::nor::MAIN_TRAILER + 4;
        let version: [u8; 4] = self.nor[offset..offset + 4].try_into().unwrap();
        version.iter().all(u8::is_ascii_digit).then_some(version)
    }

    pub fn save(&mut self, directory: &std::path::Path) -> Result<(), String> {
        let write = |name: &str, bytes: &[u8]| {
            std::fs::write(directory.join(name), bytes)
                .map_err(|error| format!("write {name}: {error}"))
        };
        if std::mem::take(&mut self.nor_changed) {
            write(l6nor::device::MAIN_NOR_FILE, &self.nor)?;
        }
        if std::mem::take(&mut self.rtc_changed) {
            write("panel-rtc.bin", self.rtc.bytes())?;
        }
        if std::mem::take(&mut self.panel_changed)
            && let Some(flash) = &self.panel_flash
        {
            write(l6nor::state::PANEL_FLASH_FILE, flash)?;
        }
        Ok(())
    }
}
