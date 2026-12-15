//! Create a card or edit its settings without replacing existing media.
use l6fw::Model;
use sd_image::pad_settings::SoundPad;
use std::path::{Path, PathBuf};

#[derive(clap::Subcommand)]
pub enum Command {
    /// Create a 4 GiB FAT32 card with optional files and pad assignments.
    Create {
        path: PathBuf,
        #[arg(long)]
        model: Model,
        #[arg(long, value_name = "CARD_PATH=HOST_PATH", value_parser = file)]
        file: Vec<(String, PathBuf)>,
        #[arg(long)]
        sound_pad: Vec<SoundPad>,
        #[arg(long)]
        no_system_file: bool,
    },
    /// Create a card from a declarative specification.
    Build {
        path: PathBuf,
        #[arg(long)]
        spec: PathBuf,
    },
    /// Install sound-pad assignments on an existing card.
    SetPads {
        card: PathBuf,
        #[arg(long)]
        model: Model,
        #[arg(long, required = true)]
        sound_pad: Vec<SoundPad>,
    },
    /// Copy the contents of a folder into a new card.
    Import {
        path: PathBuf,
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        model: Model,
    },
    /// Create the demo card from a firmware package.
    Demo {
        path: PathBuf,
        #[arg(long)]
        firmware_package: PathBuf,
    },
}

fn file(value: &str) -> Result<(String, PathBuf), String> {
    value
        .split_once('=')
        .map(|(card, host)| (card.into(), host.into()))
        .ok_or_else(|| "--file expects CARD_PATH=HOST_PATH".into())
}

pub fn run(command: Command) -> Result<(), Box<dyn std::error::Error>> {
    match command {
        Command::Create {
            path,
            model,
            file,
            sound_pad,
            no_system_file,
        } => {
            sd_image::create_with(
                &path,
                model,
                &sd_image::Contents {
                    files: file,
                    sound_pads: sound_pad,
                    omit_system_file: no_system_file,
                },
            )?;
            println!("Created 4 GiB FAT32 card: {}", path.display());
        }
        Command::Build { path, spec } => {
            sd_image::spec::CardSpec::load(&spec)?
                .build(&path, spec.parent().unwrap_or(Path::new(".")))?;
            println!("Created card: {}", path.display());
        }
        Command::SetPads {
            card,
            model,
            sound_pad,
        } => {
            sd_image::pad_settings::apply(&card, model, &sound_pad)?;
            println!("Updated pad settings on {}", card.display());
        }
        Command::Import {
            path,
            directory,
            model,
        } => {
            sd_image::from_directory(&path, &directory, model)?;
            println!("Created card from folder: {}", path.display());
        }
        Command::Demo {
            path,
            firmware_package,
        } => {
            sd_image::create(&path, &firmware_package)?;
            println!("Created 4 GiB demo card: {}", path.display());
        }
    }
    Ok(())
}
