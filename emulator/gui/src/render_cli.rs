use crate::patches_window::Selection;
use l6fw::Model;
use std::path::PathBuf;

#[derive(clap::Args)]
pub(crate) struct PanelArgs {
    pub model: Model,
    #[arg(long)]
    pub output: PathBuf,
    #[arg(long)]
    pub data: Option<PathBuf>,
    #[arg(long)]
    pub powered_off: bool,
    #[arg(long)]
    pub notice: Option<String>,
    #[arg(long)]
    pub notice_error: bool,
    #[arg(long)]
    pub applying: bool,
    #[arg(long)]
    pub firmware_dialog: bool,
}

#[derive(clap::Args)]
pub(crate) struct PatchSelectionArgs {
    #[arg(long, value_delimiter = ',')]
    firmware: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    sd_card: Vec<String>,
    #[arg(long, value_delimiter = ',', value_parser = assignment)]
    effects: Vec<Option<(String, String)>>,
    #[arg(long, value_parser = ["display", "midi", "effects", "audio"])]
    pub category: Option<String>,
    #[arg(long)]
    pub no_card: bool,
}

impl PatchSelectionArgs {
    pub fn selection(&self) -> Option<Selection> {
        (!self.firmware.is_empty() || !self.sd_card.is_empty() || !self.effects.is_empty())
            .then(|| selection(&self.firmware, &self.sd_card, &self.effects))
    }
}

#[derive(clap::Args)]
pub(crate) struct PatchesArgs {
    pub model: Model,
    #[arg(long)]
    pub output: PathBuf,
    #[command(flatten)]
    pub selection: PatchSelectionArgs,
    #[arg(long, value_delimiter = ',')]
    active_firmware: Vec<String>,
    #[arg(long, value_delimiter = ',')]
    active_sd_card: Vec<String>,
    #[arg(long, value_delimiter = ',', value_parser = assignment)]
    active_effects: Vec<Option<(String, String)>>,
    #[arg(long)]
    pub error: Option<String>,
}

impl PatchesArgs {
    pub fn active_selection(&self) -> Selection {
        selection(
            &self.active_firmware,
            &self.active_sd_card,
            &self.active_effects,
        )
    }
}

fn selection(
    firmware: &[String],
    sd_card: &[String],
    effects: &[Option<(String, String)>],
) -> Selection {
    let patches = |names: &[String]| {
        names
            .iter()
            .filter(|name| !name.is_empty())
            .cloned()
            .collect()
    };
    Selection::new(patches(firmware), patches(sd_card))
        .with_effect_replacements(effects.iter().flatten().cloned().collect())
}

fn assignment(value: &str) -> Result<Option<(String, String)>, String> {
    if value.is_empty() {
        return Ok(None);
    }
    value
        .split_once('=')
        .filter(|(slot, effect)| !slot.is_empty() && !effect.is_empty())
        .map(|(slot, effect)| Some((slot.to_owned(), effect.to_owned())))
        .ok_or_else(|| "expected SLOT=EFFECT".into())
}
