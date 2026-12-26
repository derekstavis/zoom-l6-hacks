//! What an `l6patch hle` build wrote:
//! firmware units in placement order, or an SD module and the card file it
//! stands in for.

use crate::Error;
use serde::Deserialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Deserialize)]
pub struct Bundle {
    pub model: String,
    #[serde(default)]
    pub units: Vec<Unit>,
    #[serde(default)]
    pub modules: Vec<CardModule>,
    #[serde(skip)]
    pub directory: PathBuf,
}

#[derive(Debug, Deserialize)]
pub struct Unit {
    pub name: String,
    pub members: Vec<String>,
    pub wasm: String,
}

/// An SD module's wasm build and the card file the Patch loader reads.
#[derive(Debug, Deserialize)]
pub struct CardModule {
    /// The file's path on the card, as `PATCHES/<name>.bin`.
    pub file: String,
    pub members: Vec<String>,
    pub wasm: String,
}

impl CardModule {
    /// The packages the module's identity record lists, in order.
    pub fn packages(&self) -> Vec<String> {
        let package = |member: &String| member.split('+').next().unwrap_or(member).to_owned();
        self.members.iter().map(package).collect()
    }
}

impl Bundle {
    /// Read `<build>/hle/manifest.json`.
    pub fn read(build: &Path) -> Result<Self, Error> {
        let directory = build.join("hle");
        let path = directory.join("manifest.json");
        let text = std::fs::read_to_string(&path)
            .map_err(|error| Error::Payload(format!("{}: {error}", path.display())))?;
        let mut bundle: Self = serde_json::from_str(&text)
            .map_err(|error| Error::Payload(format!("{}: {error}", path.display())))?;
        if bundle.model != "l6max" {
            return Err(Error::Payload(format!(
                "the host emulator does not model {}",
                bundle.model
            )));
        }
        bundle.directory = directory;
        Ok(bundle)
    }

    pub fn wasm(&self, unit: &Unit) -> Result<Vec<u8>, Error> {
        self.read_file(&unit.wasm)
    }

    pub fn module_wasm(&self, module: &CardModule) -> Result<Vec<u8>, Error> {
        self.read_file(&module.wasm)
    }

    /// The build directory that holds the card files, `PATCHES/` included.
    pub fn build_directory(&self) -> &Path {
        self.directory.parent().unwrap_or(&self.directory)
    }

    fn read_file(&self, name: &str) -> Result<Vec<u8>, Error> {
        let path = self.directory.join(name);
        std::fs::read(&path).map_err(|error| Error::Payload(format!("{}: {error}", path.display())))
    }
}
