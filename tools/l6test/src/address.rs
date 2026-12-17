//! Addresses: the stable, readable name of every node a run knows about.
//!
//! An address reads from general to specific, levels separated by `.`:
//! `<kind>.<model>.<subject>[.<backend>]`. Sources have no model; the tool that built
//! an artifact is recorded beside it, not in its address.
//! Addresses identify; they are never part of a key, so renaming costs no
//! run. See `docs/development/testing.md#addresses`.
//!
//! Every address uses only lowercase ASCII letters, digits and `- . _ + @`
//! (a source's path also `/`), so case-sensitive and case-insensitive
//! file systems agree and no Unicode normalization applies.
use l6fw::Model;
use smoke_core::Backend;
use std::{fmt, str::FromStr};

/// What a node is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    /// A file only read.
    Source,
    /// An unpacked update package, stock or patched.
    Package,
    /// The image a guest boots.
    Firmware,
    /// The SD Patch loader.
    Loader,
    /// SD modules, built or hosted.
    Modules,
    /// An SD card image, including staged update bytes.
    Card,
    /// A saved or reseeded flash image.
    Flash,
    /// One case on one model and backend.
    Test,
}

impl Kind {
    pub(crate) const ALL: [Kind; 8] = [
        Kind::Source,
        Kind::Package,
        Kind::Firmware,
        Kind::Loader,
        Kind::Modules,
        Kind::Card,
        Kind::Flash,
        Kind::Test,
    ];

    pub(crate) fn name(self) -> &'static str {
        match self {
            Kind::Source => "source",
            Kind::Package => "package",
            Kind::Firmware => "firmware",
            Kind::Loader => "loader",
            Kind::Modules => "modules",
            Kind::Card => "card",
            Kind::Flash => "flash",
            Kind::Test => "test",
        }
    }

    /// Whether addresses of this kind name a model.
    fn has_model(self) -> bool {
        self != Kind::Source
    }
}

/// A node's address.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Address {
    pub(crate) kind: Kind,
    pub(crate) model: Option<Model>,
    pub(crate) subject: String,
    pub(crate) backend: Option<Backend>,
}

impl Address {
    /// A file only read, by its path from the repository root.
    pub(crate) fn source(path: &str) -> Self {
        Self {
            kind: Kind::Source,
            model: None,
            subject: path.to_owned(),
            backend: None,
        }
    }

    /// An artifact of `kind` for `model`.
    pub(crate) fn artifact(kind: Kind, model: Model, subject: impl Into<String>) -> Self {
        Self {
            kind,
            model: Some(model),
            subject: subject.into(),
            backend: None,
        }
    }

    /// Case `case` on `model` and `backend`. A single-model case's id
    /// already starts with its model, which is not repeated.
    pub(crate) fn test(case: &str, model: Model, backend: Backend) -> Self {
        let subject = case
            .strip_prefix(model.name())
            .and_then(|rest| rest.strip_prefix('.'))
            .unwrap_or(case);
        Self {
            kind: Kind::Test,
            model: Some(model),
            subject: subject.to_owned(),
            backend: Some(backend),
        }
    }
}

/// The longest directory name a run gives a test. File systems allow 255
/// bytes; the rest leaves room for suffixes such as `.building`.
const DIRECTORY_NAME_MAX: usize = 200;

impl Address {
    /// A directory name for the node: its address without the kind, or,
    /// past [`DIRECTORY_NAME_MAX`] bytes, a prefix and a digest of the whole
    /// address.
    pub(crate) fn directory_name(&self) -> String {
        let full = self.to_string();
        let name = &full[self.kind.name().len() + 1..];
        if name.len() <= DIRECTORY_NAME_MAX {
            return name.to_owned();
        }
        let digest = crate::hashing::digest(&serde_json::json!(full));
        let mut end = DIRECTORY_NAME_MAX - 17;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        format!("{}-{}", &name[..end], &digest[..16])
    }
}

impl fmt::Display for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind.name())?;
        if let Some(model) = self.model {
            write!(f, ".{}", model.name())?;
        }
        write!(f, ".{}", self.subject)?;
        if let Some(backend) = self.backend {
            write!(f, ".{}", backend.name())?;
        }
        Ok(())
    }
}

impl FromStr for Address {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        let invalid = || format!("invalid address {text:?}");
        let (kind, rest) = text.split_once('.').ok_or_else(invalid)?;
        let kind = Kind::ALL
            .into_iter()
            .find(|candidate| candidate.name() == kind)
            .ok_or_else(invalid)?;
        let (model, rest) = if kind.has_model() {
            let (model, rest) = rest.split_once('.').ok_or_else(invalid)?;
            (Some(model.parse::<Model>()?), rest)
        } else {
            (None, rest)
        };
        let (subject, backend) = if kind == Kind::Test {
            let (subject, backend) = rest.rsplit_once('.').ok_or_else(invalid)?;
            let backend = [Backend::Headless, Backend::Gui]
                .into_iter()
                .find(|candidate| candidate.name() == backend)
                .ok_or_else(invalid)?;
            (subject, Some(backend))
        } else {
            (rest, None)
        };
        let allowed = |c: char| {
            c.is_ascii_lowercase()
                || c.is_ascii_digit()
                || "-._+@".contains(c)
                || (kind == Kind::Source && c == '/')
        };
        if subject.is_empty() || !subject.chars().all(allowed) {
            return Err(invalid());
        }
        Ok(Self {
            kind,
            model,
            subject: subject.to_owned(),
            backend,
        })
    }
}

/// Check a case id: lowercase levels separated by `.`, none empty, from the
/// characters addresses allow.
pub(crate) fn check_case_id(id: &str) -> Result<(), String> {
    let level = |level: &str| {
        !level.is_empty()
            && level
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || "-_+@".contains(c))
    };
    if id.split('.').all(level) {
        Ok(())
    } else {
        Err(format!(
            "case id {id:?} must be lowercase levels separated by `.`, each of a-z, 0-9 and `-_+@`"
        ))
    }
}

/// A patch selection as one address level: `fw-NAME` for a patch in
/// firmware, `sd-NAME` for one on the card, `fx-EFFECT@SLOT` for an effect
/// the SD bundle puts in a slot and `fw-fx-EFFECT@SLOT` for one the firmware
/// does, joined with `_` in the order given. (`,` separates `--case`
/// patterns, and `+` is the catalog's own feature spelling.)
pub(crate) fn patch_set<'a>(
    placed: impl IntoIterator<Item = (Placement, &'a str)>,
    effects: impl IntoIterator<Item = (Placement, &'a str, &'a str)>,
) -> String {
    let mut parts: Vec<String> = placed
        .into_iter()
        .map(|(placement, name)| format!("{}-{name}", placement.prefix()))
        .collect();
    parts.extend(
        effects
            .into_iter()
            .map(|(placement, slot, effect)| match placement {
                Placement::Sd => format!("fx-{effect}@{slot}"),
                Placement::Firmware => format!("fw-fx-{effect}@{slot}"),
            }),
    );
    if parts.is_empty() {
        "stock".into()
    } else {
        parts.join("_")
    }
}

/// Where a patch is installed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Placement {
    Firmware,
    Sd,
}

impl Placement {
    fn prefix(self) -> &'static str {
        match self {
            Placement::Firmware => "fw",
            Placement::Sd => "sd",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_directory_names_are_shortened_with_a_digest() {
        let short = Address::test("l6max.boot.boot", Model::L6max, Backend::Headless);
        assert_eq!(short.directory_name(), "l6max.boot.boot.headless");
        let long_case = format!("l6max.matrix.{}", "fw-midi-sync_".repeat(20));
        let long = Address::test(&long_case, Model::L6max, Backend::Headless);
        let name = long.directory_name();
        assert_eq!(name.len(), DIRECTORY_NAME_MAX);
        let other = Address::test(&format!("{long_case}x"), Model::L6max, Backend::Headless);
        assert_ne!(other.directory_name(), name);
        assert_eq!(name, long.directory_name());
    }

    #[test]
    fn addresses_round_trip() {
        for text in [
            "source.patches/looper/src/engine_ui.c",
            "package.l6max.stock",
            "firmware.l6max.fw-midi-sync_fw-rate-44k1hz+usb-host",
            "modules.l6max.sd-plateau_fx-plateau@room",
            "card.l6.update.fw-midi-sync",
            "test.l6max.matrix.prebuilt.sd-knob-dialog_fw-midi-sync.headless",
            "test.l6.panel.ui-input.gui",
        ] {
            let address: Address = text.parse().unwrap();
            assert_eq!(address.to_string(), text);
        }
    }

    #[test]
    fn invalid_addresses_are_refused() {
        for text in [
            "firmware.l6max",
            "firmware.x1.fw-looper",
            "test.l6max.panel",
            "test.l6max.panel.tty",
            "package.l6max.Stock",
            "package.l6max.a b",
            "source.patches/looper:main.c",
            "card.l6max.update/x",
            "widget.l6max.x",
        ] {
            assert!(text.parse::<Address>().is_err(), "{text}");
        }
    }

    #[test]
    fn a_single_model_case_does_not_repeat_its_model() {
        let single = Address::test("l6max.audio.audio-input", Model::L6max, Backend::Headless);
        assert_eq!(single.to_string(), "test.l6max.audio.audio-input.headless");
        let shared = Address::test("midi.host-midi-sync", Model::L6, Backend::Gui);
        assert_eq!(shared.to_string(), "test.l6.midi.host-midi-sync.gui");
        // A case named like a model is not mistaken for its prefix.
        let named = Address::test("l6maxx.x", Model::L6max, Backend::Headless);
        assert_eq!(named.to_string(), "test.l6max.l6maxx.x.headless");
    }

    #[test]
    fn patch_sets_name_placement_and_slots() {
        let set = patch_set(
            [
                (Placement::Sd, "knob-dialog"),
                (Placement::Firmware, "rate-44k1hz+usb-host"),
            ],
            [(Placement::Sd, "room", "plateau")],
        );
        assert_eq!(
            set,
            "sd-knob-dialog_fw-rate-44k1hz+usb-host_fx-plateau@room"
        );
        assert_eq!(
            patch_set(
                [(Placement::Firmware, "knob-dialog")],
                [(Placement::Firmware, "room", "velvet")]
            ),
            "fw-knob-dialog_fw-fx-velvet@room"
        );
        assert_eq!(patch_set([], []), "stock");
    }

    #[test]
    fn case_ids_are_checked() {
        assert!(check_case_id("l6max.matrix.sd-plateau_fx-plateau@room").is_ok());
        for id in ["", "midi..x", "Midi.x", "midi.x y", "midi/x", "midi.x,y"] {
            assert!(check_case_id(id).is_err(), "{id}");
        }
    }
}
