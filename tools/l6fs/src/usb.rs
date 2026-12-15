//! Host FAT file access through the MCU's USB mass-storage implementation.
use l6max_host::{
    engine::Options,
    headless::Headless,
    usb_storage::{MassStorage, UsbDisk},
};
use std::{
    ffi::OsString,
    fs::File,
    io::Write,
    time::{Duration, Instant},
};
#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    engine: l6max_host::engine::EngineArgs,
    /// File operation after --: list [DIR], get SD_PATH HOST_PATH, or put HOST_PATH SD_PATH.
    #[arg(last = true, required = true, num_args = 1.., value_name = "FILE_COMMAND")]
    command: Vec<OsString>,
}

#[derive(clap::Parser)]
#[command(name = "l6fs usb --")]
struct FileCli {
    #[command(subcommand)]
    command: FileCommand,
}

#[derive(clap::Subcommand)]
enum FileCommand {
    List {
        #[arg(default_value = "/")]
        directory: String,
    },
    Get {
        sd: String,
        host: std::path::PathBuf,
    },
    Put {
        host: std::path::PathBuf,
        sd: String,
    },
}

pub fn run(args: Args) -> Result<(), Box<dyn std::error::Error>> {
    use clap::Parser;
    let command =
        FileCli::parse_from(std::iter::once("l6fs usb --".into()).chain(args.command)).command;
    let options = Options::from_cli(args.engine)?;
    if options.sd_image.is_none() {
        return Err("--sd-image is required".into());
    }
    let headless = Headless::start(&options)?;
    headless.file_transfer()?;
    let usb = headless.engine.usb.as_ref().unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    let config = loop {
        match usb.enumerate() {
            Ok(c) => break c,
            Err(e) if e.raw_os_error() == Some(libc::ENODEV) && Instant::now() < deadline => {
                headless.wait(1000)?
            }
            Err(e) => return Err(e.into()),
        }
    };
    let endpoints = config
        .storage
        .ok_or("firmware is not in USB File Transfer mode")?;
    let disk = UsbDisk::new(MassStorage::new(usb, endpoints))?;
    let mut volume = sd_image::Volume::open(disk)?;
    match command {
        FileCommand::List { directory } => {
            for entry in volume.entries(&directory)? {
                println!(
                    "{} {:>10} {}",
                    if entry.directory { "dir " } else { "file" },
                    entry.length,
                    entry.name
                );
            }
        }
        FileCommand::Get { sd, host } => {
            let bytes = volume.read(&sd)?;
            File::create(host)?.write_all(&bytes)?;
            println!("Read {} bytes from {sd}", bytes.len());
        }
        FileCommand::Put { host, sd } => {
            let bytes = std::fs::read(host)?;
            volume.write(&sd, &bytes)?;
            println!("Wrote {} bytes to {sd}", bytes.len());
        }
    }
    volume.flush()?;
    Ok(())
}
