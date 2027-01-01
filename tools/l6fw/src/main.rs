use clap::{Parser, Subcommand};
use l6fw::{repack, unpack};
use std::{path::PathBuf, process::ExitCode};

#[derive(Parser)]
#[command(about = "Inspect and rebuild LiveTrak firmware packages")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Unpack an update package into a directory.
    Unpack { source: PathBuf, output: PathBuf },
    /// Assemble an update package from an unpacked directory.
    Repack {
        input: PathBuf,
        output: PathBuf,
        #[arg(long)]
        recompute_checksum: bool,
    },
    /// Write a package with a recomputed update checksum.
    UpdateChecksum { input: PathBuf, output: PathBuf },
    /// Report the sizes and digests of the update images.
    UpdateImages { input: PathBuf },
    /// Extract an L6max MAIN image's GUI fonts and bitmaps as JSON.
    GuiAssets { main: PathBuf, output: PathBuf },
}

fn run() -> Result<(), String> {
    match Cli::parse().command {
        Command::Unpack { source, output } => unpack(&source, &output),
        Command::Repack {
            input,
            output,
            recompute_checksum,
        } => repack(&input, &output, recompute_checksum),
        Command::GuiAssets { main, output } => {
            let image = std::fs::read(main).map_err(|error| error.to_string())?;
            let assets = l6fw::gui_assets::l6max(&image)?;
            let json = serde_json::to_vec(&assets).map_err(|error| error.to_string())?;
            std::fs::write(output, json).map_err(|error| error.to_string())
        }
        Command::UpdateChecksum { input, output } => {
            let mut package = std::fs::read(input).map_err(|error| error.to_string())?;
            l6fw::update::recompute_checksum(&mut package).map_err(|error| error.to_string())?;
            l6fw::update::validate(&package).map_err(|error| error.to_string())?;
            std::fs::write(output, package).map_err(|error| error.to_string())
        }
        Command::UpdateImages { input } => {
            use sha2::{Digest, Sha256};
            let package = std::fs::read(input).map_err(|error| error.to_string())?;
            let images = l6fw::update::images(&package).map_err(|error| error.to_string())?;
            println!(
                "{}",
                serde_json::json!({"main_nor_payload_bytes":images.main_nor_payload.len(),"main_nor_payload_sha256":format!("{:x}",Sha256::digest(images.main_nor_payload)),"panel_flash_bytes":images.panel_flash.len(),"panel_flash_sha256":format!("{:x}",Sha256::digest(images.panel_flash))})
            );
            Ok(())
        }
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}
