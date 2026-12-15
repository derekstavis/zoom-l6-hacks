mod card;
mod usb;

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    about = "Prepare LiveTrak SD cards and access USB storage",
    arg_required_else_help = true
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Prepare a FAT32 card or edit pad assignments.
    Card {
        #[command(subcommand)]
        command: card::Command,
    },
    /// Access files through the guest's USB mass-storage controller.
    Usb(usb::Args),
}

fn main() {
    let result = match Cli::parse().command {
        Command::Card { command } => card::run(command),
        Command::Usb(args) => usb::run(args),
    };
    if let Err(error) = result {
        eprintln!("l6fs: {error}");
        std::process::exit(1);
    }
}
